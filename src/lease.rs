//! Work leases (ADR 0014). An agent or the daemon claims an item before
//! working on it, so two workers never take the same item. A lease is a file
//! under `hallmark/leases/<id>.json`; it expires on its own, so a crashed
//! worker can't hold an item forever.

use std::fs;

use jiff::{SignedDuration, Timestamp};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::error::{ErrorCode, HallError, Result};
use crate::item::{Item, ItemId, State};
use crate::journal::Hall;
use crate::repo::Repo;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Lease {
    pub item: ItemId,
    /// assayer, fixer, builder, shipper, delivery.
    pub role: String,
    /// Who holds it: `daemon:<pid>`, or an agent's name.
    pub holder: String,
    pub acquired: Timestamp,
    pub expires: Timestamp,
    /// Random, one per claim: the same holder's next claim is another one,
    /// and a clock can give two claims the same time. Empty in a lease that
    /// an older hall wrote.
    #[serde(default)]
    pub claim: String,
}

impl Lease {
    /// Whether both are the same claim, renewed or not.
    pub fn same_claim(&self, other: &Lease) -> bool {
        self.item == other.item
            && self.role == other.role
            && self.holder == other.holder
            && self.acquired == other.acquired
            && self.claim == other.claim
    }

    pub fn live(&self, now: Timestamp) -> bool {
        self.expires > now
    }
}

fn path(hall: &Hall, id: ItemId) -> std::path::PathBuf {
    hall.leases_dir().join(format!("{id}.json"))
}

/// The item's lease, if one is live.
pub fn current(hall: &Hall, id: ItemId) -> Option<Lease> {
    let l: Lease = serde_json::from_str(&fs::read_to_string(path(hall, id)).ok()?).ok()?;
    l.live(Timestamp::now()).then_some(l)
}

/// Every live lease in the repo.
pub fn all(hall: &Hall) -> Vec<Lease> {
    let now = Timestamp::now();
    let Ok(rd) = fs::read_dir(hall.leases_dir()) else {
        return Vec::new();
    };
    rd.flatten()
        .filter_map(|e| serde_json::from_str::<Lease>(&fs::read_to_string(e.path()).ok()?).ok())
        .filter(|l| l.live(now))
        .collect()
}

/// Claims `id` for `holder`, or renews the holder's own lease. Another live
/// holder means `CLAIMED` (exit 7).
pub fn claim(
    hall: &Hall,
    id: ItemId,
    role: &str,
    holder: &str,
    ttl: SignedDuration,
) -> Result<Lease> {
    hall.with_repo_lock(|| claim_locked(hall, id, role, holder, ttl))
}

/// `claim`, for a caller that already holds the repo lock.
fn claim_locked(
    hall: &Hall,
    id: ItemId,
    role: &str,
    holder: &str,
    ttl: SignedDuration,
) -> Result<Lease> {
    claim_at(hall, id, role, holder, ttl, Timestamp::now())
}

fn claim_at(
    hall: &Hall,
    id: ItemId,
    role: &str,
    holder: &str,
    ttl: SignedDuration,
    now: Timestamp,
) -> Result<Lease> {
    if let Some(l) = current(hall, id)
        && l.holder != holder
    {
        return Err(claimed(&l));
    }
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|e| HallError::internal(format!("no randomness: {e}")))?;
    let lease = Lease {
        item: id,
        role: role.to_string(),
        holder: holder.to_string(),
        acquired: now,
        expires: now + ttl,
        claim: random.iter().map(|b| format!("{b:02x}")).collect(),
    };
    fs::create_dir_all(hall.leases_dir())?;
    write(&path(hall, id), &lease)?;
    Ok(lease)
}

fn write(p: &std::path::Path, lease: &Lease) -> Result<()> {
    let tmp = p.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(lease)?)?;
    fs::rename(&tmp, p)?;
    Ok(())
}

/// The most items in `state` that `[parallel]` lets run at once.
fn limit(repo: &Repo, state: State) -> u32 {
    let par = &repo.config.parallel;
    match state {
        State::Checks => par.checks,
        State::Review => par.review,
        State::Fixing => par.fix,
        State::Hallmarked => par.ship,
        _ => 0,
    }
    .max(1)
}

/// Releases the holder's lease. Releasing someone else's live lease is
/// `CLAIMED`; releasing nothing is fine.
pub fn release(hall: &Hall, id: ItemId, holder: &str) -> Result<bool> {
    hall.with_repo_lock(|| {
        match current(hall, id) {
            Some(l) if l.holder != holder => return Err(claimed(&l)),
            None if !path(hall, id).exists() => return Ok(false),
            _ => {}
        }
        match fs::remove_file(path(hall, id)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    })
}

/// Ends this very claim, for a worker that is done. A newer claim stays, even
/// one by the same holder: its work goes on.
pub fn release_claim(hall: &Hall, lease: &Lease) -> Result<bool> {
    hall.with_repo_lock(|| {
        let p = path(hall, lease.item);
        let now: Lease = match fs::read_to_string(&p) {
            Ok(s) => serde_json::from_str(&s)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        if !now.same_claim(lease) {
            return Ok(false);
        }
        fs::remove_file(p)?;
        Ok(true)
    })
}

/// Gives the holder's claim on `id` another `ttl` and keeps its identity, so
/// the worker can still end it. False when the claim is gone or someone
/// else's; one that ran out is extended while nobody has claimed the item.
pub fn renew(
    hall: &Hall,
    id: ItemId,
    role: &str,
    holder: &str,
    ttl: SignedDuration,
) -> Result<bool> {
    hall.with_repo_lock(|| {
        let p = path(hall, id);
        let mut now: Lease = match fs::read_to_string(&p) {
            Ok(s) => serde_json::from_str(&s)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e.into()),
        };
        if now.holder != holder || now.role != role {
            return Ok(false);
        }
        now.expires = Timestamp::now() + ttl;
        write(&p, &now)?;
        Ok(true)
    })
}

/// Ends the Builder's lease on `id`: a person's session took the item over
/// (ADR 0084), and the run stops when it sees that ([`Watch`]). Other roles
/// keep theirs.
pub fn take_over(hall: &Hall, id: ItemId) -> Result<()> {
    let builds = || current(hall, id).is_some_and(|l| l.role == crate::builder::ACTOR);
    if !builds() {
        return Ok(());
    }
    hall.with_repo_lock(|| {
        if builds() {
            fs::remove_file(path(hall, id))?;
        }
        Ok(())
    })
}

/// How long a claim outlasts the longest its run may take.
const MARGIN: SignedDuration = SignedDuration::from_mins(10);

/// A run without a time limit gets this much.
const NO_LIMIT: SignedDuration = SignedDuration::from_hours(24);

/// A lease that a run needs for as long as it goes on.
#[derive(Debug, Clone)]
pub struct Watch {
    path: std::path::PathBuf,
    lease: Lease,
    /// Set for a fixer, whose own `hall fixed` ends its claim: where to see
    /// that the fix is in.
    fixes: Option<Hall>,
}

impl Watch {
    pub fn new(hall: &Hall, l: &Lease) -> Watch {
        Watch {
            path: path(hall, l.item),
            lease: l.clone(),
            fixes: None,
        }
    }

    /// The watch of a fixer. It submits its work itself, which ends its claim
    /// before it exits: that isn't a take-over.
    pub fn of_fixer(hall: &Hall, l: &Lease) -> Watch {
        Watch {
            fixes: Some(hall.clone()),
            ..Watch::new(hall, l)
        }
    }

    /// Before an engine starts: gives this very claim enough time for a run
    /// of `run_secs` (0: no limit), so it can't run out while the engine
    /// edits. False when the claim is over, even when nobody has claimed the
    /// item since: then nothing may start.
    pub fn begin(&self, hall: &Hall, run_secs: u64) -> Result<bool> {
        hall.with_repo_lock(|| {
            let mut now = match fs::read_to_string(&self.path) {
                Ok(s) => serde_json::from_str::<Lease>(&s)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
                Err(e) => return Err(e.into()),
            };
            let at = Timestamp::now();
            if !now.same_claim(&self.lease) || !now.live(at) {
                return Ok(false);
            }
            let run = match i64::try_from(run_secs) {
                Ok(s) if s > 0 => SignedDuration::from_secs(s).min(NO_LIMIT),
                _ => NO_LIMIT,
            };
            let ttl = self.lease.expires.duration_since(self.lease.acquired);
            now.expires = now.expires.max(at + ttl.max(run + MARGIN));
            write(&self.path, &now)?;
            Ok(true)
        })
    }

    /// Whether the lease is gone, or another claim's, unless the fixer it
    /// belongs to has submitted its fix. One small file; what can't be read
    /// now is asked again later.
    pub fn lost(&self) -> bool {
        let over = match fs::read_to_string(&self.path) {
            Ok(s) => serde_json::from_str::<Lease>(&s).is_ok_and(|l| !l.same_claim(&self.lease)),
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        };
        over && !self.submitted()
    }

    /// The fix moves the item on before it ends the claim.
    fn submitted(&self) -> bool {
        self.fixes.as_ref().is_some_and(|hall| {
            hall.load_item(self.lease.item)
                .is_ok_and(|i| matches!(i.state, State::Checks | State::Review))
        })
    }
}

/// The items a role may work on now, best first.
///
/// - assayer: checks or review, oldest ticket first.
/// - fixer: fixing. shipper: hallmarked.
/// - delivery: development with a rebase request (ADR 0030).
/// - builder: development that no session works on (ADR 0084).
///
/// Each phase takes at most its `[parallel]` count at once: while that many
/// items in the phase are leased by others, it offers none. Held items,
/// child items and items leased by someone else are skipped.
pub fn candidates(repo: &Repo, role: &str, holder: &str) -> Result<Vec<Item>> {
    let items = repo.index()?.items(false)?;
    let leases = all(&repo.hall);
    let now = crate::worker::now();
    // Each phase runs up to `[parallel]` items at once (ADR 0026).
    let par = &repo.config.parallel;
    let busy = |state: State| {
        leases
            .iter()
            .filter(|l| l.role == role && l.holder != holder)
            .filter(|l| items.iter().any(|i| i.id == l.item && i.state == state))
            .count() as u32
    };
    let room = |state: State| match state {
        // The Delivery office rebases one item at a time, and the Builder
        // builds one at a time.
        State::Development => {
            matches!(role, "delivery" | "builder") && busy(State::Development) < 1
        }
        State::Checks => busy(State::Checks) < par.checks.max(1),
        State::Review => busy(State::Review) < par.review.max(1),
        State::Fixing => busy(State::Fixing) < par.fix.max(1),
        State::Hallmarked => busy(State::Hallmarked) < par.ship.max(1),
        _ => false,
    };
    let mut out: Vec<(jiff::Timestamp, Item)> = items
        .iter()
        .filter(|i| match role {
            "assayer" => matches!(i.state, State::Checks | State::Review),
            "fixer" => i.state == State::Fixing,
            "shipper" => i.state == State::Hallmarked,
            "delivery" => {
                i.state == State::Development
                    && (i.rebase.is_some() || i.feedback.is_some() || i.ci_fix.is_some())
            }
            "builder" => crate::builder::buildable(i, &items, now),
            _ => false,
        })
        .filter(|i| room(i.state))
        .filter(|i| i.hold.is_none() && i.parent.is_none())
        .filter(|i| !leases.iter().any(|l| l.item == i.id && l.holder != holder))
        .cloned()
        .map(|i| {
            let when = repo
                .hall
                .ticket(i.id)
                .map(|t| t.queued_at)
                .unwrap_or(i.state_since);
            (when, i)
        })
        .collect();
    out.sort_by_key(|(t, i)| (*t, i.id));
    Ok(out.into_iter().map(|(_, i)| i).collect())
}

/// Claims the next item for `role` (or `only` that item), folded fresh
/// from its journal. `None` when there is no work.
pub fn claim_next(
    repo: &Repo,
    role: &str,
    holder: &str,
    ttl: SignedDuration,
    only: Option<ItemId>,
) -> Result<Option<(Item, Lease)>> {
    claim_next_where(repo, role, holder, ttl, |i| only.is_none_or(|o| o == i.id))
}

/// [`claim_next`] among the items that `wanted` accepts.
pub fn claim_next_where(
    repo: &Repo,
    role: &str,
    holder: &str,
    ttl: SignedDuration,
    wanted: impl Fn(&Item) -> bool,
) -> Result<Option<(Item, Lease)>> {
    for cand in candidates(repo, role, holder)? {
        if !wanted(&cand) {
            continue;
        }
        // Re-check the phase limit under the lock: other slots may have
        // claimed since `candidates` took its snapshot.
        let res = repo.hall.with_repo_lock(|| {
            let busy = all(&repo.hall)
                .iter()
                .filter(|l| l.role == role && l.holder != holder && l.item != cand.id)
                .filter(|l| {
                    repo.hall
                        .load_item(l.item)
                        .is_ok_and(|i| i.state == cand.state)
                })
                .count() as u32;
            if busy >= limit(repo, cand.state) {
                return Ok(None);
            }
            claim_locked(&repo.hall, cand.id, role, holder, ttl).map(Some)
        });
        match res {
            Ok(None) => continue,
            Ok(Some(l)) => return Ok(Some((repo.hall.load_item(cand.id)?, l))),
            Err(e) if e.code == ErrorCode::Claimed => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

fn claimed(l: &Lease) -> HallError {
    HallError::new(
        ErrorCode::Claimed,
        format!(
            "{} is claimed by {} ({}) until {}",
            l.item,
            l.holder,
            l.role,
            l.expires.strftime("%H:%M:%S")
        ),
    )
    .next([
        format!("hall status {}", l.item),
        "hall next --role <role>".into(),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_claim_lasts_as_long_as_its_engine_may_take() {
        let dir = tempfile::tempdir().unwrap();
        let hall = Hall::new(dir.path());
        hall.create().unwrap();
        let id = ItemId(1);
        let ttl = SignedDuration::from_mins(30);
        let l = claim(&hall, id, "fixer", "a", ttl).unwrap();
        let watch = Watch::new(&hall, &l);
        let left = || {
            current(&hall, id)
                .unwrap()
                .expires
                .duration_since(Timestamp::now())
        };
        assert!(watch.begin(&hall, 60).unwrap());
        assert!(left() > SignedDuration::from_mins(29), "never shorter");
        // The role may run an hour, twice its claim.
        assert!(watch.begin(&hall, 3600).unwrap());
        assert!(left() > SignedDuration::from_mins(69));
        assert!(watch.begin(&hall, 0).unwrap());
        assert!(left() > SignedDuration::from_hours(24));
        assert!(!watch.lost(), "still the same claim");
    }

    /// The bridge from specs/FailoverClaim.tla to this file. Random histories
    /// of its actions run against the real lease file: runs that share
    /// holders claim, see their claim expire, start engines and end late.
    /// After each step the invariants of the spec must hold.
    #[test]
    fn random_histories_keep_the_invariants_of_the_failover_spec() {
        struct Run {
            holder: &'static str,
            claim: Lease,
            ended: bool,
        }
        let ttl = SignedDuration::from_mins(5);
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut roll = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        // Each case the spec's mutations need, so the walk can't miss them.
        let (mut same_holder_refused, mut expired_refused, mut late_end) = (0, 0, 0);
        for _ in 0..60 {
            let dir = tempfile::tempdir().unwrap();
            let hall = Hall::new(dir.path());
            hall.create().unwrap();
            let id = ItemId(1);
            let file = || {
                fs::read_to_string(path(&hall, id))
                    .ok()
                    .map(|s| serde_json::from_str::<Lease>(&s).unwrap())
            };
            let mut runs: Vec<Run> = Vec::new();
            for _ in 0..25 {
                let before = file();
                let live = before.clone().filter(|l| l.live(Timestamp::now()));
                match roll(5) {
                    // Claim(r, h)
                    0 | 1 => {
                        let holder = ["a", "b"][roll(2)];
                        let free = live.as_ref().is_none_or(|l| l.holder == holder);
                        let got = claim(&hall, id, "fixer", holder, ttl);
                        assert_eq!(got.is_ok(), free);
                        if let Ok(claim) = got {
                            assert!(!runs.iter().any(|r| r.claim.same_claim(&claim)));
                            runs.push(Run {
                                holder,
                                claim,
                                ended: false,
                            });
                        }
                    }
                    // Expire
                    2 => {
                        if let Some(mut l) = before {
                            l.expires = Timestamp::now() - SignedDuration::from_secs(1);
                            write(&path(&hall, id), &l).unwrap();
                        }
                    }
                    // Start(r): FallbackHoldsItsClaim
                    3 if !runs.is_empty() => {
                        let n = roll(runs.len());
                        let r = &runs[n];
                        let watch = Watch::new(&hall, &r.claim);
                        let holds = live.as_ref().is_some_and(|l| l.same_claim(&r.claim));
                        assert_eq!(watch.begin(&hall, 60).unwrap(), holds);
                        if holds {
                            assert!(file().unwrap().same_claim(&r.claim));
                        } else {
                            assert_eq!(file(), before, "a refused start changes nothing");
                            same_holder_refused +=
                                u32::from(live.is_some_and(|l| l.holder == r.holder));
                            expired_refused +=
                                u32::from(before.is_some_and(|l| l.same_claim(&r.claim)));
                        }
                    }
                    // Finish(r): EndsOnlyItsClaim
                    _ if !runs.is_empty() => {
                        let n = roll(runs.len());
                        let r = &mut runs[n];
                        if std::mem::replace(&mut r.ended, true) {
                            continue;
                        }
                        let own = before.as_ref().is_some_and(|l| l.same_claim(&r.claim));
                        assert_eq!(release_claim(&hall, &r.claim).unwrap(), own);
                        if own {
                            assert_eq!(file(), None);
                        } else {
                            late_end += u32::from(before.is_some());
                            assert_eq!(file(), before, "a newer claim stays");
                        }
                    }
                    _ => {}
                }
                // OnlyTheLatestClaim
                if let Some(l) = file() {
                    assert!(l.same_claim(&runs.last().unwrap().claim));
                }
            }
        }
        assert!(same_holder_refused > 0 && expired_refused > 0 && late_end > 0);
    }

    #[test]
    fn a_worker_ends_only_its_own_claim() {
        let dir = tempfile::tempdir().unwrap();
        let hall = Hall::new(dir.path());
        hall.create().unwrap();
        let id = ItemId(1);
        let ttl = SignedDuration::from_mins(5);
        let old = claim(&hall, id, "fixer", "a", ttl).unwrap();
        // The same holder claims the item again; the first worker ends late.
        let new = claim(&hall, id, "fixer", "a", ttl).unwrap();
        assert!(!release_claim(&hall, &old).unwrap());
        assert_eq!(current(&hall, id), Some(new.clone()));
        assert_eq!(
            claim(&hall, id, "fixer", "b", ttl).unwrap_err().code,
            ErrorCode::Claimed
        );
        // A renewed claim is still the worker's to end.
        assert!(renew(&hall, id, "fixer", "a", SignedDuration::from_hours(1)).unwrap());
        let renewed = current(&hall, id).unwrap();
        assert!(renewed.same_claim(&new) && renewed.expires > new.expires);
        assert!(!renew(&hall, id, "fixer", "b", ttl).unwrap());
        assert!(release_claim(&hall, &new).unwrap());
        assert!(!release_claim(&hall, &new).unwrap());
        assert!(!renew(&hall, id, "fixer", "a", ttl).unwrap());
    }

    #[test]
    fn one_holder_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let hall = Hall::new(dir.path());
        hall.create().unwrap();
        let id = ItemId(1);
        let a = claim(&hall, id, "fixer", "a", SignedDuration::from_mins(5)).unwrap();
        assert_eq!(a.holder, "a");
        // Renewing your own lease is fine; someone else gets CLAIMED.
        claim(&hall, id, "fixer", "a", SignedDuration::from_mins(5)).unwrap();
        let err = claim(&hall, id, "fixer", "b", SignedDuration::from_mins(5)).unwrap_err();
        assert_eq!(err.code, ErrorCode::Claimed);
        assert_eq!(err.code.exit_code(), 7);
        assert_eq!(
            release(&hall, id, "b").unwrap_err().code,
            ErrorCode::Claimed
        );
        assert!(release(&hall, id, "a").unwrap());
        assert!(!release(&hall, id, "a").unwrap());
        claim(&hall, id, "fixer", "b", SignedDuration::from_mins(5)).unwrap();
    }

    #[test]
    fn expired_leases_are_free() {
        let dir = tempfile::tempdir().unwrap();
        let hall = Hall::new(dir.path());
        hall.create().unwrap();
        claim(
            &hall,
            ItemId(2),
            "assayer",
            "a",
            SignedDuration::from_secs(-1),
        )
        .unwrap();
        assert!(current(&hall, ItemId(2)).is_none());
        assert!(all(&hall).is_empty());
        claim(
            &hall,
            ItemId(2),
            "assayer",
            "b",
            SignedDuration::from_mins(1),
        )
        .unwrap();
        assert_eq!(all(&hall).len(), 1);
    }
}
