//! Slices (ADR 0068, ADR 0092): a decision of a plan that is too large for
//! one review becomes ordered smaller ones, each building on the one before.
//!
//! Hallmark picks the method, from the Lead's estimate: a plan in which
//! everything fits never reads this prompt or pays for its run.

use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::intake::Decision;
use crate::plans::{After, Planned, Step};

/// Which part of its stories a decision builds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Slice {
    /// From 1.
    pub n: u32,
    pub of: u32,
    pub title: String,
    /// What this part makes true. The stories' own criteria hold once every
    /// slice is built.
    pub criteria: Vec<String>,
}

/// The Lead's answer (`plugin/schemas/slices.json`).
#[derive(Debug, Default, Deserialize)]
pub struct Sliced {
    #[serde(default)]
    pub decisions: Vec<Cut>,
}

#[derive(Debug, Default, Deserialize)]
pub struct Cut {
    #[serde(default)]
    pub decision: u32,
    #[serde(default)]
    pub slices: Vec<RawSlice>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawSlice {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub criteria: Vec<String>,
    #[serde(default)]
    pub covers: Vec<i64>,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub estimate_lines: u64,
    #[serde(default)]
    pub approach: String,
}

/// The decisions one review can't hold, by number. One on a held story
/// waits: its answer may change its size.
pub fn too_large(steps: &[Step], stories: &[Planned], max_lines: u64) -> Vec<u32> {
    let held = |n: &u32| stories.iter().any(|s| s.n == *n && s.question.is_some());
    steps
        .iter()
        .filter(|d| matches!(d.decision, Decision::New | Decision::FollowUp))
        .filter(|d| d.estimate_lines.is_some_and(|n| n > max_lines))
        .filter(|d| !d.stories.iter().any(held))
        .map(|d| d.n)
        .collect()
}

/// The criteria of a decision's stories, in the order the prompt numbers
/// them.
fn criteria<'a>(step: &Step, stories: &'a [Planned]) -> Vec<&'a str> {
    stories
        .iter()
        .filter(|s| step.stories.contains(&s.n))
        .flat_map(|s| s.story.criteria.iter().map(String::as_str))
        .collect()
}

/// The Lead's prompt for these decisions.
pub fn prompt(
    whose: &str,
    large: &[u32],
    steps: &[Step],
    stories: &[Planned],
    map: &str,
    max_lines: u64,
) -> String {
    let mut s = format!(
        "These decisions of your plan are too large for one review, which holds at most \
         {max_lines} changed lines. Cut each one into slices.\n\n{whose}"
    );
    for d in steps.iter().filter(|d| large.contains(&d.n)) {
        s.push_str(&format!(
            "<decision n=\"{}\">\nestimate: {} lines\n",
            d.n,
            d.estimate_lines.unwrap_or(0)
        ));
        if !d.approach.is_empty() {
            s.push_str(&format!("approach: {}\n", d.approach));
        }
        for p in stories.iter().filter(|p| d.stories.contains(&p.n)) {
            s.push_str(&format!(
                "story: {}\nrequest: {}\n",
                p.story.title,
                p.request.trim()
            ));
        }
        for (n, c) in (1..).zip(criteria(d, stories)) {
            s.push_str(&format!("criterion {n}: {c}\n"));
        }
        s.push_str("</decision>\n\n");
    }
    s.push_str(&format!(
        "How to cut:\n\
         - A slice is a thin path through every layer it needs, so that something new works \
         when it is merged. Never one layer at a time (\"the schema\", then \"the API\").\n\
         - They are built in order, each on the one before, and the repository builds, passes \
         its tests and can be released after every one.\n\
         - Each is at most {max_lines} lines with its tests. Use the fewest that are: every \
         slice costs a review.\n\
         - Put first what the rest needs, and what could prove the approach wrong.\n\
         - Every criterion above is covered by a slice; add nothing the stories don't ask for.\n\n\
         Paths are relative to the repository root, which is your working directory.\n\n\
         <repository>\n{map}\n</repository>\n"
    ));
    s
}

/// Puts the slices in place of the decisions they cut, and numbers the plan
/// again. A cut that breaks a rule leaves its decision whole. Returns the
/// decisions and what couldn't be sliced, and why.
pub fn cut(
    steps: Vec<Step>,
    stories: &[Planned],
    large: &[u32],
    answer: Result<Sliced, String>,
    max_lines: u64,
) -> (Vec<Step>, Vec<String>) {
    let mut whole = Vec::new();
    let mut out: Vec<Step> = Vec::new();
    // The last step each decision became: what waits for it waits for that.
    let mut last: BTreeMap<u32, u32> = BTreeMap::new();
    for step in steps {
        let was = step.n;
        let next = out.len() as u32 + 1;
        let slices: &[RawSlice] = if large.contains(&was) {
            match find(&answer, &step, stories, max_lines) {
                Ok(slices) => slices,
                Err(why) => {
                    whole.push(format!(
                        "D{next} stays one item of about {} lines, over \
                         intake.max_item_lines ({max_lines}): {why}",
                        step.estimate_lines.unwrap_or(0)
                    ));
                    &[]
                }
            }
        } else {
            &[]
        };
        let of = slices.len() as u32;
        for (i, s) in (0..).zip(slices) {
            let first = i == 0;
            out.push(Step {
                n: next + i,
                // Only the first builds on another item directly.
                decision: if first { step.decision } else { Decision::New },
                target: step.target.filter(|_| first),
                stories: step.stories.clone(),
                after: if first {
                    step.after.clone()
                } else {
                    Vec::new()
                },
                paths: s.paths.clone(),
                estimate_lines: Some(s.estimate_lines),
                approach: s.approach.trim().to_string(),
                reason: step.reason.clone(),
                slice: Some(Slice {
                    n: i + 1,
                    of,
                    title: s.title.trim().to_string(),
                    criteria: clean(&s.criteria),
                }),
            });
        }
        if slices.is_empty() {
            out.push(Step { n: next, ..step });
        }
        last.insert(was, out.len() as u32);
    }
    for step in &mut out {
        for a in &mut step.after {
            if let After::Decision(d) = a {
                *d = last.get(d).copied().unwrap_or(*d);
            }
        }
        // By its new number, so after the others got theirs.
        if step.slice.as_ref().is_some_and(|s| s.n > 1) {
            step.after.push(After::Decision(step.n - 1));
        }
    }
    (out, whole)
}

/// The Lead's slices for a decision, when they hold up.
fn find<'a>(
    answer: &'a Result<Sliced, String>,
    step: &Step,
    stories: &[Planned],
    max_lines: u64,
) -> Result<&'a [RawSlice], String> {
    let cut = answer
        .as_ref()
        .map_err(Clone::clone)?
        .decisions
        .iter()
        .find(|c| c.decision == step.n)
        .ok_or("the Lead left it out")?;
    valid(&cut.slices, criteria(step, stories).len(), max_lines)?;
    Ok(&cut.slices)
}

fn clean(criteria: &[String]) -> Vec<String> {
    criteria
        .iter()
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty())
        .collect()
}

/// Whether these slices do what they are for, given how many criteria the
/// decision has.
fn valid(slices: &[RawSlice], criteria: usize, max_lines: u64) -> Result<(), String> {
    if slices.len() < 2 {
        return Err("the Lead found no way to slice it".into());
    }
    let mut covered = BTreeSet::new();
    for (n, s) in (1..).zip(slices) {
        if s.title.trim().is_empty() || clean(&s.criteria).is_empty() {
            return Err(format!("slice {n} has no title or no criteria"));
        }
        if s.estimate_lines == 0 || s.estimate_lines > max_lines {
            return Err(format!(
                "slice {n} is an estimated {} lines",
                s.estimate_lines
            ));
        }
        covered.extend(s.covers.iter().filter_map(|c| usize::try_from(*c).ok()));
    }
    match (1..=criteria).find(|c| !covered.contains(c)) {
        Some(c) => Err(format!("no slice covers its criterion {c}")),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intake::Story;

    fn story(n: u32) -> Planned {
        Planned {
            n,
            request: "r".into(),
            question: None,
            story: Story {
                title: format!("S{n}"),
                criteria: vec!["one".into(), "two".into()],
                priority: "next".into(),
                reason: String::new(),
                duplicate_of: None,
            },
        }
    }

    fn step(n: u32, lines: u64, after: &[u32]) -> Step {
        Step {
            n,
            decision: Decision::New,
            target: None,
            stories: vec![n],
            after: after.iter().map(|d| After::Decision(*d)).collect(),
            paths: vec![],
            estimate_lines: Some(lines),
            approach: String::new(),
            reason: "why".into(),
            slice: None,
        }
    }

    fn raw(lines: u64, covers: &[i64]) -> RawSlice {
        RawSlice {
            title: "Part".into(),
            criteria: vec!["it works".into()],
            covers: covers.to_vec(),
            estimate_lines: lines,
            ..Default::default()
        }
    }

    fn answer(slices: Vec<RawSlice>) -> Result<Sliced, String> {
        Ok(Sliced {
            decisions: vec![Cut {
                decision: 2,
                slices,
            }],
        })
    }

    #[test]
    fn slices_take_their_decisions_place_in_order() {
        let stories = [story(1), story(2), story(3)];
        let mut steps = vec![step(1, 50, &[]), step(2, 900, &[1]), step(3, 60, &[2])];
        steps[1].decision = Decision::FollowUp;
        steps[1].target = "H-0009".parse().ok();
        let large = too_large(&steps, &stories, 400);
        assert_eq!(large, [2]);
        let a = answer(vec![raw(300, &[1]), raw(300, &[1, 2]), raw(300, &[2])]);
        let (got, whole) = cut(steps, &stories, &large, a, 400);
        assert!(whole.is_empty(), "{whole:?}");
        let after: Vec<Vec<After>> = got.iter().map(|s| s.after.clone()).collect();
        let d = After::Decision;
        // What waited for the whole waits for its last slice.
        assert_eq!(
            after,
            [vec![], vec![d(1)], vec![d(2)], vec![d(3)], vec![d(4)]]
        );
        let numbers: Vec<u32> = got.iter().map(|s| s.n).collect();
        assert_eq!(numbers, [1, 2, 3, 4, 5]);
        assert_eq!(got[1].decision, Decision::FollowUp);
        assert_eq!((got[2].decision, got[2].target), (Decision::New, None));
        assert_eq!(got[3].slice.as_ref().map(|s| (s.n, s.of)), Some((3, 3)));
    }

    #[test]
    fn a_cut_that_breaks_a_rule_leaves_the_decision_whole() {
        let stories = [story(1), story(2)];
        let steps = [step(1, 50, &[]), step(2, 900, &[1])];
        for (answer, why) in [
            (answer(vec![raw(300, &[1, 2])]), "no way to slice it"),
            (
                answer(vec![raw(300, &[1]), raw(300, &[1])]),
                "its criterion 2",
            ),
            (answer(vec![raw(300, &[1]), raw(401, &[2])]), "401 lines"),
            (answer(vec![raw(300, &[1]), raw(0, &[2])]), "0 lines"),
            (Ok(Sliced::default()), "left it out"),
            (Err("the run failed".into()), "the run failed"),
        ] {
            let (got, whole) = cut(steps.to_vec(), &stories, &[2], answer, 400);
            assert_eq!(got, steps);
            assert!(whole[0].contains(why), "{whole:?}");
        }
    }

    #[test]
    fn what_fits_or_waits_for_an_answer_is_not_sliced() {
        let mut s = story(1);
        assert!(too_large(&[step(1, 400, &[])], std::slice::from_ref(&s), 400).is_empty());
        s.question = Some(crate::plans::Asked {
            qid: "Q-1".into(),
            text: "?".into(),
            options: vec![],
            default: None,
            answer: None,
        });
        assert!(too_large(&[step(1, 900, &[])], &[s], 400).is_empty());
    }
}
