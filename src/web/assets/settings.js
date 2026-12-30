// Settings (ADR 0104): a setup wizard, then every setting. Loaded before
// app.js, whose helpers (hall, esc, draw, …) it uses once the page runs.
// Each change is one `hall config` command, so hall checks every value and
// keeps the file's comments.
'use strict';

const SETUP_STEPS = [
  ['engines', 'AI engines', 'Which AI tools can hall use on this machine?'],
  ['roles', 'Who does what', 'Pick the AI for each job.'],
  ['limits', 'Limits', 'How much may the AI spend, and for how long may it run?'],
  ['automation', 'Automation', 'What may hall do on its own?'],
  ['project', 'Your project', 'How is this project checked and shipped?'],
  ['notify', 'Notifications', 'How should hall reach you?'],
];
const MORE = [['all', 'All settings', 'Every setting, by its name in the file.'], ['system', 'System', 'The daemon, health checks and extensions.']];

// Plain words for the settings the wizard shows. `names` are a choice's
// values in words; `eg` is an example for free text; `risk` is a warning.
// Defaults come from hall.
const WORDS = {
  'budget.daily': { label: 'Everything, per day', help: 'All AI work in this project stops for the day when it reaches this. It starts again at 00:00 UTC, or when you grant more on the Usage page.' },
  'budget.per_item': { label: 'Each item', help: 'One item stops and asks you when it has used this much.' },
  gates_timeout: { label: 'Each project check', help: 'A check (such as your tests) that runs longer than this is stopped and counts as failed.' },
  stuck_after: { label: 'Tell me it looks stuck after', help: 'An item with no news for this long is flagged.' },

  autopilot: { label: 'Who starts new work', help: 'Who takes the next item from the backlog.', names: { manual: 'I start everything', assisted: 'hall suggests, I start', autopilot: 'hall starts items by itself' } },
  builder: { label: 'Let hall write the code', help: 'hall builds started items itself when you are not working on them. Off: only your own sessions build.' },
  auto_ready: { label: 'Send finished work to review by itself', help: 'Work that looks done goes to review without asking you, unless a question is still open.' },
  'plan.wip': { label: 'Items in progress at once', help: 'hall starts no more items than this. 0 means no limit.' },
  'intake.split': { label: 'Split large requests', help: 'Whether a large request becomes several items that are built side by side.', names: { auto: 'When it helps', off: 'Never' } },
  max_rejects: { label: 'Failed reviews before hall asks you', help: 'After this many rejected reviews, the item waits for you.' },
  'merge.mode': { label: 'Merge approved work', help: 'What happens to a pull request that passed review.', names: { off: 'I merge myself', auto: 'hall merges it' } },
  'merge.require_ci': { label: 'Wait for CI before merging', help: 'hall merges only when the pull request’s own checks on GitHub pass.' },
  'merge.needs_person': { label: 'When the reviewer asks for a person', help: 'The reviewer can say that someone should look at a change before it merges.', names: { hold: 'Wait for a person’s approval', note: 'Merge, and note it on the pull request' } },
  'capture.mode': { label: 'Edits made outside an item', help: 'What happens when an AI session changes code without an item to track it.', names: { gate: 'Block them', ask: 'Ask me', off: 'Allow them' } },
  'sandbox.mode': { label: 'Keep AI commands in a sandbox', help: 'A sandbox stops the commands an AI runs from touching the rest of your computer. In automatic mode, Claude runs commands without the sandbox on Windows when hall runs outside WSL. Antigravity requires its own working sandbox in automatic mode, even on Windows. Where a sandbox is needed and can’t start, the run fails.', risk: 'With “Never”, an AI command can read, change or delete whatever you can on this computer, and send it anywhere.', names: { auto: 'Yes, except for Claude on Windows outside WSL', required: 'Always: refuse to run without it', off: 'Never (not safe)' } },
  'sandbox.allow_write': { label: 'More folders AI commands may change', help: 'Opens these folders for commands to write in, such as a package cache. To let them read one in your home folder too, also add it to “Tools and folders AI commands may read”. Antigravity automatically opens ~/.cache/nix for writes when Nix is allowed. It also opens Cargo’s registry and git folders for writes when Cargo is allowed and caches are shared.', risk: 'Commands can change or delete anything in these folders, and your other projects may use what they leave there.', eg: '~/.cache/nix' },
  'sandbox.allow_read': { label: 'Tools and folders AI commands may read', help: 'Opens these folders for commands to read and run programs from, such as a language’s tools in your home folder. This list never lets them write there. A list you set replaces the default, so keep the entries you still need.' },
  'sandbox.deny_read': { label: 'Files kept from the AI', help: 'Closes these files and folders, such as your keys and sign-ins, to the AI and its commands. Still applies when the sandbox is off, but then only the AI’s own file tools are sure to be stopped, not its commands. A list you set replaces the default, so keep the entries you still want closed.' },
  'sandbox.domains': { label: 'Internet hosts AI commands may reach', help: 'Opens these hosts to commands, for example to download packages. With none, commands reach no host, except that a new project’s first item always gets its stack’s package registries.', risk: 'Commands can download from these hosts, and send them your code or anything else they can read.', eg: 'registry.npmjs.org' },
  'sandbox.unix_sockets': { label: 'Programs on this computer that AI commands may talk to', help: 'Opens these socket files, which programs such as the Nix daemon listen on. With none, commands connect to no socket, except that Antigravity automatically opens the Nix daemon socket for Nix commands. The program that answers works outside the sandbox.', eg: '/private/var/run/nix-daemon.socket' },
  'sandbox.local_binding': { label: 'Let AI commands start a local server', help: 'In Claude’s sandbox, on: commands may listen on this computer’s own address (localhost), which tests that start a server need. Off: they can’t. It changes nothing for other AIs: hall doesn’t pass this switch to Antigravity.' },
  'sandbox.remove_env': { label: 'Environment variables kept from the AI', help: 'Closes off these variables, which often hold keys and tokens: they are removed from every AI run. Still applies when the sandbox is off. A list you set replaces the default, so keep the entries you still want removed.' },
  'sandbox.private_caches': { label: 'Separate package downloads for each item', help: 'On: in runs that write code, package managers download into the item’s own folder, so nothing reaches your shared caches or another item. Each item downloads its packages again. Off: they use your shared caches, as far as the sandbox lets them (a new project’s first item always uses its own folder). Codex can’t use the item’s folder while it is in its sandbox.' },

  base: { label: 'Main branch', help: 'New work starts from this branch, and is compared with it.', eg: 'main' },
  target: { label: 'Where finished work goes', help: 'A pull request on GitHub, or straight into the main branch on this machine.', names: { github: 'A pull request on GitHub', local: 'Merged on this machine' } },
  gates: { label: 'Checks that must pass', help: 'The commands that prove a change works, such as tests. One per line, run in order.', eg: 'npm test' },
  rules: { label: 'Files with your project’s rules', help: 'The reviewer reads these and holds changes to them. One per line.', eg: 'CLAUDE.md' },
  verify_command: { label: 'Try the running app', help: 'An optional command that starts the app and tries it.', eg: './scripts/smoke.sh' },
  branch: { label: 'Branch names', help: 'The name of each item’s branch. {id} and {slug} are filled in.', eg: 'hm/{id}-{slug}' },
  worktree: { label: 'How a working copy is made', help: 'The command that makes a separate folder for an item. {repo}, {id}, {branch}, {slug} and {base} are filled in.', eg: 'git worktree add ../{repo}-{id} -b {branch}' },
  ship: { label: 'How work is sent to GitHub', help: 'The command that opens the pull request. Change it only if your team does this its own way.', eg: 'git push -u origin {branch} && gh pr create --base {base} --title {title} --body-file {body_file}' },

  'notify.desktop': { label: 'On this computer', help: 'Show a desktop notification.' },
  'notify.phone': { label: 'On your phone', help: 'Install the free ntfy app, then subscribe to the last part of this address (the topic). Anyone who knows the topic can read the messages, so keep it hard to guess. Telegram works too: telegram://<bot-token>@<chat-id>.', eg: 'ntfy://ntfy.sh/hallmark-k3j9x2' },
  'notify.slack': { label: 'In Slack', help: 'An incoming-webhook address from your Slack workspace.', eg: 'https://hooks.slack.com/services/…' },
  'notify.quiet_hours': { label: 'Quiet hours', help: 'Your phone stays silent between these times.', eg: '22:00-07:30' },
  'notify.digest': { label: 'Morning summary at', help: 'One message a day with what happened. Leave it empty for none.', eg: '08:30', blank: true },
  'notify.remind': { label: 'Remind me every', help: 'How often hall repeats something you have not answered.' },
  'notify.route.question': { label: 'A question for you', help: 'Where hall asks it.' },
  'notify.route.escalated': { label: 'Something went wrong', help: 'An item that hall could not finish by itself.' },
  'notify.route.stuck': { label: 'An item looks stuck', help: 'No news for a while.' },
  'notify.route.ready': { label: 'Work looks done', help: 'An item waits for you to say it is finished.' },
  'notify.route.budget': { label: 'A limit was reached', help: 'Work paused because of a spending limit.' },
  'notify.route.session_waiting': { label: 'A session waits for you', help: 'Claude Code is waiting for your answer.' },
  'notify.route.learnings': { label: 'New learnings', help: 'Something hall learned from a review.' },
};
const CHANNELS = [['desktop', 'Computer'], ['phone', 'Phone'], ['slack', 'Slack'], ['digest', 'Morning summary']];

// What [sandbox] holds in and what it doesn't: keep it true to
// runner::settings and docs/configuration.md, "The sandbox".
const SANDBOX_ABOUT = `<div class="small about">
    <p><b>What it covers.</b> Claude and Antigravity follow the lists below. In the sandbox, commands normally write only in their working copy, the temp folder, the repo’s git directory and the folders you add below. They reach only the hosts and sockets you list, with the exceptions below.</p>
    <p><b>Antigravity.</b> With permission to run Nix, Antigravity can write to <code>~/.cache/nix</code> and use the Nix daemon socket. With permission to run Cargo, it can write to Cargo’s registry and git folders only when caches are shared.</p>
    <p><b>What it does not cover.</b> The project checks that hall runs itself, such as your tests, and a fixer that isn’t <code>claude -p</code> both run as you, outside the sandbox. Codex, Gemini CLI, OpenCode and engines you add use their own sandbox, if any. Of these lists, they follow only the removed environment variables.</p>
    <p><b>New projects.</b> hall builds a new project’s first item only with Claude, in its sandbox, always with its stack’s package registries and separate package caches. With another AI, or without the sandbox, that item waits for you, and no setting changes that.</p>
    <p><a href="https://github.com/tiagocolombo/hallmark/blob/main/docs/configuration.md#the-sandbox" target="_blank" rel="noopener noreferrer">Read more about the sandbox</a></p></div>`;

// Sections of a step: a title, its settings and, if any, HTML above them.
const STEP_KEYS = {
  automation: [
    ['Starting and building', ['autopilot', 'builder', 'auto_ready', 'plan.wip', 'intake.split']],
    ['Reviewing and merging', ['merge.mode', 'merge.require_ci', 'merge.needs_person', 'max_rejects']],
    ['Safety', ['capture.mode']],
    ['The sandbox', ['mode', 'allow_write', 'allow_read', 'deny_read', 'domains', 'unix_sockets', 'local_binding', 'remove_env', 'private_caches'].map((k) => `sandbox.${k}`), SANDBOX_ABOUT],
  ],
  project: [
    ['Checks', ['gates', 'rules', 'verify_command']],
    ['Branches and shipping', ['base', 'target', 'branch', 'worktree', 'ship']],
  ],
  notify: [
    ['Where', ['notify.desktop', 'notify.phone', 'notify.slack', 'notify.quiet_hours', 'notify.digest', 'notify.remind']],
    ['What goes where', ['question', 'escalated', 'stuck', 'ready', 'budget', 'session_waiting', 'learnings'].map((k) => `notify.route.${k}`)],
  ],
};

// role in hall's replies, its table in the config, its name, what it does,
// whether it changes files, and the Claude model it suits.
const JOBS = [
  ['intake', 'intake', 'Planner', 'Turns your request into a plan.', false, 'sonnet'],
  ['builder', 'build', 'Builder', 'Writes the code.', true, 'sonnet'],
  ['reviewer', 'review', 'Reviewer', 'Checks every change before it ships.', false, 'opus'],
  ['fixer', 'fix', 'Fixer', 'Repairs what the reviewer or the checks found.', true, 'sonnet'],
  ['librarian', 'librarian', 'Librarian', 'Remembers what was learned.', false, 'haiku'],
];

const SU = { repo: null, queue: Promise.resolve(), fresh: new Set() };
function resetSetup(repo) {
  Object.assign(SU, {
    repo, doctor: null, checks: null, at: 0, checking: new Set(), checkErr: null, entries: [], routes: [],
    err: {}, setupErr: {}, setting: new Set(), saved: null, pick: {}, mode: {}, q: '',
  });
}

const entry = (key) => SU.entries.find((e) => e.key === key);
const isSet = (key) => ['repo', 'user', 'project'].includes((entry(key) || {}).source);
const word = (e) => WORDS[e.key] || {};
// "budget.fix.max_usd" without words of its own reads "Fix · max usd".
const labelOf = (e) => word(e).label || cap(e.key.split('.').slice(e.key.includes('.') ? 1 : 0).join(' · ').replace(/_/g, ' '));
const fid = (key) => 'set-' + key.replace(/[^\w-]/g, '-');

// ------------------------------------------------------------------ saving

// hall's message without the setting's name in front.
function plainError(e, key) {
  const m = String((e && e.message) || 'That did not work.');
  return m.startsWith(key + ': ') ? m.slice(key.length + 2) : m;
}

// Runs `hall config` commands in order and stops at the first refusal. Saves
// wait for one another: each rewrites the whole file. `commands` can be a
// function, read when its turn comes. What was typed stays on the page when
// hall refuses it.
function saveAll(rowKey, commands, said = 'Saved') {
  const job = SU.queue.then(() => saveNow(rowKey, commands, said));
  SU.queue = job.catch(() => {});
  return job;
}

async function saveNow(rowKey, commands, said) {
  const list = typeof commands === 'function' ? commands() : commands;
  S.running++;
  let e = null;
  for (const args of list) {
    e = errorOf(await hall(['config', ...args]));
    if (e) { e = plainError(e, args.find((a) => !['set', 'unset', '--user'].includes(a))); break; }
  }
  S.running--;
  if (!rowOf(rowKey)) {
    // The person has moved to another step.
    if (e) toast(`Not saved: ${e}`, true);
  } else if (e) {
    SU.err[rowKey] = e;
    SU.saved = null;
  } else {
    delete SU.err[rowKey];
    delete SU.mode[rowKey];
    if (list.length) SU.saved = [rowKey, said];
  }
  await redrawRow(rowKey, !e);
  return !e;
}
const rowOf = (rowKey) => document.querySelector(`#main [data-key="${CSS.escape(rowKey)}"]`);
const setArgs = (key, value) => ['set', key, '--', value];
const unsetArgs = (key) => ['unset', key];

// Draws again and keeps what is typed in every row; `fresh` rebuilds this
// row from what hall now says. The field someone is in keeps the focus.
async function redrawRow(rowKey, fresh) {
  if (fresh) SU.fresh.add(rowKey);
  await draw(true);
}

// draw() calls this right before it changes the page, so a row is never
// seen empty and nothing moves under the pointer.
function beforePatch() {
  SU.patching = true;
  const at = document.activeElement;
  const typing = at && /^(INPUT|TEXTAREA)$/.test(at.tagName) && at.type !== 'checkbox' && at.value !== '';
  for (const k of SU.fresh) {
    const row = rowOf(k);
    if (row && !(typing && row.contains(at))) row.replaceChildren();
  }
  SU.fresh.clear();
  const id = at && at.id;
  return () => {
    SU.patching = false;
    const el = id && !at.isConnected && document.getElementById(id);
    if (el) el.focus();
  };
}

function refuse(rowKey, message) {
  SU.err[rowKey] = message;
  SU.saved = null;
  return redrawRow(rowKey, false);
}
const errLine = (rowKey) => (SU.err[rowKey] ? `<div class="set-err" role="alert">${esc(SU.err[rowKey])}</div>` : '');

// Beside a setting's name, so that saving moves nothing on the page.
const savedMark = (rowKey) => `<span class="saved" role="status">${SU.saved && SU.saved[0] === rowKey ? `✓ ${esc(SU.saved[1])}` : ''}</span>`;

// ----------------------------------------------------------------- controls

// A setting's value in words.
function inWords(e, v) {
  if (v == null || v === '') return 'not set';
  if (v === true) return 'on';
  if (v === false) return 'off';
  if (Array.isArray(v)) return v.length ? v.map((x) => (typeof x === 'string' ? x : x.cmd)).join(', ') : 'none';
  const names = word(e).names || {};
  if (names[v]) return names[v];
  const kind = limitKind(e.key);
  if (v === 'none' && kind) return 'no limit';
  if (kind) {
    const [n, unit] = amount(kind, v);
    if (unit === '$') return usd(n);
    const name = (UNITS[kind].find(([u]) => u === unit) || [])[1];
    if (n && name) return `${n} ${kind === 'time' && Number(n) === 1 ? name.slice(0, -1) : name}`;
  }
  return String(v);
}

// The settings that are amounts: 'cap' (tokens or dollars), 'usd', 'time'.
function limitKind(key) {
  if (/^budget\.(daily|per_item)$/.test(key) || /^budget\.\w+\.daily$/.test(key)) return 'cap';
  if (/\.max_usd$/.test(key)) return 'usd';
  if (/^(budget|roles)\.\w+\.timeout$/.test(key) || ['gates_timeout', 'stuck_after', 'notify.remind', 'library.retire_after'].includes(key)) return 'time';
  return null;
}
const takesNone = (key) => /^budget\.(daily|per_item)$/.test(key) || /\.max_usd$/.test(key);
const UNITS = {
  cap: [['M', 'million tokens'], ['k', 'thousand tokens'], ['$', 'dollars']],
  usd: [['$', 'dollars']],
  time: [['s', 'seconds'], ['m', 'minutes'], ['h', 'hours'], ['d', 'days']],
};

// "20M" → ['20', 'M'], "$5" → ['5', '$'], "30m" → ['30', 'm'].
function amount(kind, v) {
  const s = String(v == null || v === 'none' ? '' : v).trim();
  if (!s) return ['', kind === 'time' ? 'm' : kind === 'cap' ? 'M' : '$'];
  if (kind === 'usd') return [s.replace(/^\$/, ''), '$'];
  if (s[0] === '$') return [s.slice(1), '$'];
  const m = s.match(/^([\d.]+)\s*([a-zA-Z]?)$/);
  if (!m) return ['', kind === 'time' ? 'm' : 'M'];
  if (kind === 'time') return m[2].toLowerCase() === 'w' ? [String(m[1] * 7), 'd'] : [m[1], m[2].toLowerCase()];
  if (!m[2]) return [String(Number(m[1]) / 1000), 'k'];
  return [m[1], m[2].toLowerCase() === 'k' ? 'k' : 'M'];
}

// The command value for a typed amount, or null when it isn't one.
function amountValue(kind, n, unit) {
  const t = String(n).trim();
  const x = Number(t);
  if (!t || !Number.isFinite(x) || x <= 0) return null;
  if (kind === 'time') return Number.isInteger(x) ? `${x}${unit}` : null;
  if (kind === 'usd') return String(x);
  return unit === '$' ? `$${x}` : `${x}${unit}`;
}

// The default, an amount of your own or no limit. `keys` are the settings
// that can hold it, the one that wins first; the first is `e`'s when none
// is set in the file.
function limitControl(e, keys) {
  const kind = limitKind(e.key);
  const row = keys[keys.length - 1];
  const custom = keys.some(isSet);
  const now = SU.mode[row] || (!custom ? 'default' : e.value === 'none' ? 'none' : 'custom');
  const def = (entry(row) || {}).default;
  const [n, unit] = amount(kind, e.value);
  const id = fid(row);
  return `<div class="row"><select id="${id}" data-limit="${esc(row)}" data-keys="${esc(keys.join(' '))}">
      <option value="default" ${now === 'default' ? 'selected' : ''}>${def == null ? 'Default' : `Default (${esc(inWords(e, def))})`}</option>
      <option value="custom" ${now === 'custom' ? 'selected' : ''}>My own amount</option>
      ${takesNone(row) ? `<option value="none" ${now === 'none' ? 'selected' : ''}>No limit</option>` : ''}</select>
    ${now === 'custom' ? `<span class="row" data-key="${esc(row)}-amount" data-amount="${esc(row)}" data-keys="${esc(keys.join(' '))}" data-now="${esc(amountValue(kind, n, unit) || '')}"><input id="${id}-n" class="amount" inputmode="decimal" value="${esc(n)}" aria-label="Amount">
      ${UNITS[kind].length > 1 ? `<select id="${id}-u" aria-label="Unit">${UNITS[kind].map(([u, w]) => `<option value="${u}" ${u === unit ? 'selected' : ''}>${w}</option>`).join('')}</select>` : `<span class="small muted" id="${id}-u" data-unit="${UNITS[kind][0][0]}">${UNITS[kind][0][1]}</span>`}</span>` : ''}</div>`;
}

// One line of a list setting. A gate can be `{ cmd, timeout }`.
const listLine = (x) => (typeof x === 'string' ? x : `{ ${Object.entries(x).filter(([, v]) => v != null).map(([k, v]) => `${k} = ${JSON.stringify(v)}`).join(', ')} }`);
function listValue(key, text) {
  const lines = text.split('\n').map((l) => l.trim()).filter(Boolean);
  return `[${lines.map((l) => (key === 'gates' && l.startsWith('{') ? l : JSON.stringify(l))).join(', ')}]`;
}

function control(e) {
  const id = fid(e.key);
  const k = esc(e.key);
  const w = word(e);
  if (e.source === 'env') return `<code>${esc(inWords(e, e.value))}</code><div class="small muted">Set by an environment variable, so it can only be changed there.</div>`;
  if (limitKind(e.key)) return limitControl(e, [e.key]);
  if (e.kind === 'bool') {
    return `<label class="switch"><input type="checkbox" role="switch" id="${id}" data-switch="${k}" ${e.value ? 'checked' : ''}><span>${e.value ? 'On' : 'Off'}</span></label>`;
  }
  if (e.kind === 'choice') {
    const values = [...e.values];
    if (e.value != null && !values.includes(e.value)) values.unshift(e.value);
    return `<select id="${id}" data-choice="${k}">${e.value == null ? '<option value="" selected>Not set</option>' : ''}${values.map((v) =>
      `<option value="${esc(v)}" ${v === e.value ? 'selected' : ''}>${esc((w.names || {})[v] || v)}</option>`).join('')}</select>`;
  }
  if (e.key.startsWith('notify.route.')) {
    const on = e.value || [];
    const known = CHANNELS.map(([c]) => c);
    const extra = on.filter((c) => !known.includes(c)).map((c) => [c, c]);
    return `<div class="row" id="${id}">${[...CHANNELS, ...extra].map(([c, name]) =>
      `<label class="check small"><input type="checkbox" id="${id}-${esc(c)}" value="${esc(c)}" data-route="${k}" ${on.includes(c) ? 'checked' : ''}>${esc(name)}</label>`).join('')}</div>`;
  }
  if (e.kind === 'list' || Array.isArray(e.value)) {
    const lines = (e.value || []).map(listLine);
    return `<textarea id="${id}" data-text="${k}" class="mono" rows="${Math.min(Math.max(lines.length, 2), 8)}" placeholder="${esc(w.eg || 'One per line')}">${esc(lines.join('\n'))}</textarea>
      <div class="small muted">One per line</div>`;
  }
  const v = e.value == null ? '' : String(e.value);
  const number = e.kind === 'integer' || e.kind === 'number';
  return `<div class="row"><input id="${id}" data-text="${k}" class="${number ? 'amount' : 'grow mono'}" ${number ? 'inputmode="numeric"' : ''} value="${esc(v)}" placeholder="${esc(w.eg ? `for example ${w.eg}` : 'not set')}">
    ${e.key === 'notify.phone' && !v ? '<button type="button" class="btn sm" data-topic>Make one for me</button>' : ''}</div>`;
}

function setRow(e, opts = {}) {
  const w = word(e);
  const help = w.help || e.help;
  const more = [];
  if (!limitKind(e.key)) more.push(`Default: ${inWords(e, e.default)}`);
  if (w.eg) more.push(`Example: ${w.eg}`);
  return `<div class="set-row" data-key="${esc(e.key)}"><div class="set-what"><label for="${fid(e.key)}"><b>${esc(labelOf(e))}</b></label> ${savedMark(e.key)}
      ${help ? `<div class="help">${esc(help)}</div>` : ''}${w.risk ? `<div class="set-warn"><b>Warning:</b> ${esc(w.risk)}</div>` : ''}${more.length ? `<div class="help">${esc(more.join(' · '))}</div>` : ''}
      ${opts.names ? `<div class="help mono">${esc(e.key)}</div>` : ''}</div>
    <div class="set-ctl">${control(e)}${errLine(e.key)}
      ${isSet(e.key) && !limitKind(e.key) ? `<button type="button" class="link small" data-reset="${esc(e.key)}">Use the default</button>` : ''}</div></div>`;
}

const section = (title, body, note) => `<section class="card" data-key="sec-${esc(title)}"><h2>${esc(title)}</h2>${note ? `<p class="small muted" style="margin:0">${note}</p>` : ''}${body}</section>`;

// ------------------------------------------------------------------ engines

const STATE = {
  ready: ['ok', 'Ready'], signed_out: ['you', 'Not signed in'], not_installed: ['', 'Not installed'],
  not_found_by_hall: ['you', 'hall can’t find it'], unknown: ['info', 'Can’t tell'],
};
const ABOUT = {
  claude: 'Uses your Claude subscription. The usual choice for every job.',
  antigravity: 'Uses your Google account, with Gemini models.',
  codex: 'Uses your ChatGPT subscription.',
  gemini: 'For Gemini Code Assist teams or a Gemini API key. With a personal Google account, use Antigravity.',
  opencode: 'Connects to many AI providers.',
};

// Asks hall about every engine, or one. Only the engines step and its
// buttons call this: it starts each CLI, so it never runs on a timer.
async function checkEngines(name) {
  const repo = SU.repo;
  const key = name || '*';
  // A named result can only update existing cards after a full check.
  if ((name && !SU.checks) || SU.checking.has(key)) return;
  SU.checking.add(key);
  const checking = SU.checking;
  const r = await hall(['engines', 'check', ...(name ? [name] : [])]);
  if (repo !== SU.repo || checking !== SU.checking) return;
  SU.checking.delete(key);
  const e = errorOf(r);
  if (e) {
    SU.checkErr = e.message;
  } else {
    SU.checkErr = null;
    const got = (r.reply && r.reply.checks) || [];
    SU.checks = name ? SU.checks.map((c) => got.find((g) => g.name === c.name) || c) : got;
    SU.at = Date.now();
  }
  if (route()[0] === 'settings') await draw(true);
}

// Puts Hallmark in an engine (`hall setup <engine>`), then asks again what
// it has. Only its button calls this.
async function setupEngine(name) {
  const repo = SU.repo;
  if (SU.setting.has(name) || SU.checking.has(name) || SU.checking.has('*')) return;
  SU.setting.add(name);
  delete SU.setupErr[name];
  await draw(true);
  const e = errorOf(await hall(['setup', name]));
  if (repo !== SU.repo) return;
  if (e) SU.setupErr[name] = e.message;
  else await checkEngines(name);
  SU.setting.delete(name);
  if (route()[0] === 'settings') await draw(true);
}

const PARTS = { hooks: 'Hooks', plugin: 'Plugin and skills', mcp: 'MCP tools' };
const PART_STATE = { ok: ['ok', 'Ready'], missing: ['', 'Not set up'], outdated: ['you', 'Out of date'], disabled: ['you', 'Disabled'], broken: ['you', 'Can’t read'] };

function integrationRows(c) {
  const i = c.integration;
  if (!i) return '';
  const busy = SU.setting.has(c.name);
  const disabled = busy || SU.checking.has(c.name) || SU.checking.has('*');
  const err = SU.setupErr[c.name];
  return `<div data-key="integration-${esc(c.name)}"><b>Hallmark in ${esc(c.title)}</b>
    <div class="small muted">So your own sessions there follow this project’s rules and are recorded.</div>
    ${i.parts.map((p) => {
      const [tone, words] = PART_STATE[p.state] || ['', p.state];
      return `<div class="row small"><span class="grow">${esc(PARTS[p.name] || p.name)}${['ok', 'missing'].includes(p.state) ? '' : `: ${esc(p.detail)}`}</span><span class="pill ${tone}">${esc(words)}</span></div>`;
    }).join('')}
    ${err ? `<div class="set-err" role="alert">Not set up: ${esc(err)}</div>` : ''}
    <div class="row"><button type="button" class="btn sm ${i.ok ? '' : 'primary'}" data-setup-engine="${esc(c.name)}" ${disabled ? 'disabled' : ''}>${busy ? '<span class="spin"></span> Setting up…' : i.ok ? 'Set up again' : 'Set up Hallmark'}</button></div></div>`;
}

function engineCard(c) {
  const [tone, words] = STATE[c.state] || STATE.unknown;
  const busy = SU.checking.has(c.name) || SU.checking.has('*');
  const jobs = SU.routes.filter((r) => r.engine === c.name).map((r) => (JOBS.find((j) => j[0] === r.role) || [])[2]).filter(Boolean);
  return `<section class="card engine ${esc(c.state)}" data-key="engine-${esc(c.name)}">
    <div class="row"><h2 class="grow">${esc(c.title)}</h2><span class="pill ${tone}">${esc(words)}</span></div>
    ${ABOUT[c.name] ? `<div class="small muted">${esc(ABOUT[c.name])}</div>` : ''}
    <div>${esc(c.detail)}${c.version ? ` <span class="small muted">${esc(c.version)}</span>` : ''}</div>
    ${jobs.length ? `<div class="small ${c.state === 'ready' || c.state === 'unknown' ? 'muted' : 'set-err'}">${c.state === 'ready' || c.state === 'unknown' ? 'Used by' : 'Not ready, but used by'}: ${esc(jobs.join(', '))}</div>` : ''}
    ${(c.steps || []).length ? `<ol class="todo">${c.steps.map((s) => `<li><div>${esc(s.does)}</div>${s.kind === 'configure'
      ? `<div><button type="button" class="btn sm primary" data-use-engine="${esc(c.name)}" data-path="${esc(c.path)}">Use it</button></div>` : copyable(s.command)}</li>`).join('')}
      ${c.steps.some((s) => s.kind !== 'configure') ? '<li>Come back here and check again.</li>' : ''}</ol>` : ''}
    ${integrationRows(c)}
    <div class="row"><button type="button" class="btn sm" data-check="${esc(c.name)}" ${busy || SU.setting.has(c.name) ? 'disabled' : ''}>${busy ? '<span class="spin"></span> Checking…' : 'Check again'}</button></div></section>`;
}

function enginesStep() {
  if (!SU.checks) {
    if (SU.checkErr) return `<section class="card"><b>hall could not check the engines</b><div>${esc(SU.checkErr)}</div><div class="row"><button type="button" class="btn" data-check="">Try again</button></div></section>`;
    if (!SU.checking.has('*')) checkEngines();
    return '<section class="card"><div class="row"><span class="spin"></span> Looking for AI tools on this machine…</div><div class="small muted">This takes a few seconds and uses no tokens.</div></section>';
  }
  const cli = SU.checks.filter((c) => c.kind !== 'api');
  const api = SU.checks.filter((c) => c.kind === 'api');
  const ready = cli.filter((c) => c.state === 'ready').length;
  const keys = api.filter((c) => c.state === 'ready').length;
  const busy = SU.checking.has('*');
  return `<section class="card" data-key="engines-sum"><div class="row"><span class="dot ${ready ? 'ok' : 'warn'}"></span>
      <b class="grow">${ready ? `${ready} ready. One is enough; a second lets another AI review the work, or step in when the first runs out.` : 'None is ready yet. Set up at least one below.'}</b>
      <span class="small muted">checked ${esc(ago(new Date(SU.at).toISOString()))}</span>
      <button type="button" class="btn sm" data-check="" ${busy || SU.setting.size ? 'disabled' : ''}>${busy ? '<span class="spin"></span> Checking…' : 'Check all again'}</button></div>
      ${SU.checkErr ? `<div class="set-err" role="alert">${esc(SU.checkErr)}</div>` : ''}</section>
    <div class="engines">${cli.map(engineCard).join('')}</div>
    <details class="card" data-key="engines-api"><summary><b>API keys, paid by use</b> <span class="small muted">optional · ${keys} set</span></summary>
      <p class="small muted">These can plan, review and remember, but not write code. The key is typed in your terminal, never on this page.</p>
      <div class="engines">${api.map(engineCard).join('')}</div></details>`;
}

// ------------------------------------------------------------------- roles

const checkOf = (name) => (SU.checks || []).find((c) => c.name === name);
const usable = (c) => c.state === 'ready' || c.state === 'unknown';

// What the picker of `where` shows: what was picked, else what hall uses.
function picked(where, now) {
  return Object.assign({ engine: '', model: '', effort: '', other: false }, now, SU.pick[where]);
}

function engineOptions(cur, writes) {
  const list = (SU.checks || []).filter((c) => c.access === 'read+write' || !writes).filter((c) => c.kind !== 'api' || usable(c) || c.name === cur);
  const known = list.some((c) => c.name === cur);
  return (known || !cur ? '' : `<option value="${esc(cur)}" selected>${esc((checkOf(cur) || {}).title || cur)}</option>`)
    + list.map((c) => `<option value="${esc(c.name)}" ${c.name === cur ? 'selected' : ''} ${usable(c) || c.name === cur ? '' : 'disabled'}>${esc(c.title)}${usable(c) ? '' : ` (${STATE[c.state][1].toLowerCase()})`}</option>`).join('');
}

// No model picked: each job keeps the Claude model it suits.
const CLAUDE_MIX = { id: '', label: 'Recommended mix: Opus reviews; Sonnet plans, builds and fixes; Haiku remembers' };

function modelPicker(where, p) {
  const models = ((checkOf(p.engine) || {}).models || []).slice();
  if (where === 'quick' && p.engine === 'claude') models.unshift(CLAUDE_MIX);
  if (p.model && !p.other && !models.some((m) => m.id === p.model)) models.unshift({ id: p.model, label: p.model });
  const other = p.other || !models.length;
  const id = fid(`${where}-${p.engine}`);
  return `<label class="field" data-key="${id}-model-f">Model${models.length ? `<select id="${id}-model" data-pick="${esc(where)}" data-part="model">
      ${models.map((m) => `<option value="${esc(m.id)}" ${!other && m.id === p.model ? 'selected' : ''}>${esc(m.label)}</option>`).join('')}
      <option value="*other" ${other ? 'selected' : ''}>Another model…</option></select>` : ''}</label>
    ${other ? `<label class="field" data-key="${id}-other-f">Model name<input id="${id}-other" class="mono" data-pick="${esc(where)}" data-part="typed" value="${esc(p.model)}" placeholder="as ${esc((checkOf(p.engine) || {}).title || p.engine || 'the engine')} calls it"></label>` : ''}`;
}

const firstModel = (engine, claude) => (engine === 'claude' ? claude : (((checkOf(engine) || {}).models || [])[0] || {}).id || '');

function roleCard([role, table, name, does, writes]) {
  const r = SU.routes.find((x) => x.role === role);
  if (!r) return '';
  const where = `role-${table}`;
  const p = picked(where, { engine: r.engine, model: r.model, effort: r.effort || '' });
  const c = checkOf(p.engine);
  const efforts = p.engine === 'claude' ? ((c || {}).efforts || []).slice() : [];
  if (p.engine === 'claude' && p.effort && !efforts.includes(p.effort)) efforts.unshift(p.effort);
  const set = ['model', 'engine', 'effort', 'tier'].some((k) => isSet(`roles.${table}.${k}`));
  // An effort from a vendor or tier has no key to remove: it is the default
  // itself, so "Automatic" would change nothing.
  const effortSet = [`roles.${table}.effort`, `budget.${table}.effort`].some(isSet);
  const inherited = !effortSet && p.engine === r.engine && r.effort;
  const note = c && !usable(c) ? `<div class="set-err">${esc(c.title)} isn’t ready: ${esc(STATE[c.state][1].toLowerCase())}. <a href="#/settings/engines">Set it up</a></div>` : '';
  return `<section class="card" data-key="${where}"><div class="row"><h2>${esc(name)}</h2><span class="grow">${savedMark(where)}</span><span class="small muted">${esc(does)}</span></div>
    <div class="pickers"><label class="field">AI engine<select id="${where}-engine" data-pick="${where}" data-part="engine">${engineOptions(p.engine, writes)}</select></label>
      ${modelPicker(where, p)}
      ${efforts.length ? `<label class="field" data-key="${where}-effort-f">Effort<select id="${where}-effort" data-pick="${where}" data-part="effort">
        ${inherited ? '' : `<option value="" ${p.effort ? '' : 'selected'}>Automatic</option>`}${efforts.map((x) => `<option value="${esc(x)}" ${x === p.effort ? 'selected' : ''}>${esc({ low: 'Low: quick', medium: 'Medium', high: 'High: thinks longer', xhigh: 'Very high', max: 'Maximum: slowest' }[x] || x)}${inherited && x === r.effort ? ' (default)' : ''}</option>`).join('')}</select></label>` : ''}</div>
    ${note}${errLine(where)}
    ${r.fallbacks && r.fallbacks.length ? `<div class="small muted">If that fails: ${esc(r.fallbacks.join(', then '))}</div>` : ''}
    ${SU.pick[where] && !p.model.trim() ? '<div class="small muted">Not saved yet: type the model’s name to finish.</div>' : ''}
    ${set ? `<div class="row"><button type="button" class="link small" data-role-reset="${table}">Use the default</button></div>` : ''}</section>`;
}

function rolesStep() {
  const checked = SU.checks ? '' : `<section class="card" data-key="roles-check" style="border-color:var(--warn)"><b>First, see which AI tools are ready</b>
    <div>The lists below fill in once hall has looked.</div><div class="row"><a class="btn primary" href="#/settings/engines">Check my engines</a></div></section>`;
  const quick = (SU.checks || []).filter((c) => usable(c) && c.access === 'read+write');
  let quickCard = '';
  if (quick.length) {
    const start = (quick.find((c) => c.state === 'ready') || quick[0]).name;
    const q = picked('quick', { engine: start, model: firstModel(start, '') });
    quickCard = `<section class="card" data-key="quick"><h2>Quick setup: one AI for everything ${savedMark('quick')}</h2>
      <div class="pickers"><label class="field">AI engine<select id="quick-engine" data-pick="quick" data-part="engine">${quick.map((c) => `<option value="${esc(c.name)}" ${c.name === q.engine ? 'selected' : ''}>${esc(c.title)}</option>`).join('')}</select></label>
      ${modelPicker('quick', q)}</div>
      ${errLine('quick')}<div class="row"><button type="button" class="btn primary" data-quick>Use it for every job</button><span class="small muted">Replaces the choices below.</span></div></section>`;
  }
  return checked + quickCard + JOBS.map(roleCard).join('') + fallbackCard();
}

function fallbackCard() {
  const e = entry('engines.fallback');
  if (!e) return '';
  const now = e.value || [];
  const p = picked('fallback', {});
  return `<section class="card" data-key="fallback"><h2>When an AI is unavailable ${savedMark('fallback')}</h2>
    <p class="small muted" style="margin:0">If a job’s AI runs out of usage or doesn’t answer, hall tries these in order. Default: none, so the work waits.</p>
    ${now.map((f, i) => `<div class="row"><span class="mono grow">${i + 1}. ${esc(f)}</span><button type="button" class="btn sm" data-fb-remove="${i}">Remove</button></div>`).join('') || '<div class="empty">None yet.</div>'}
    ${SU.checks ? `<div class="pickers"><label class="field">Add an AI engine<select id="fallback-engine" data-pick="fallback" data-part="engine"><option value="" ${p.engine ? '' : 'selected'}>Choose…</option>${engineOptions(p.engine, false)}</select></label>
      ${p.engine ? modelPicker('fallback', p) : ''}</div>` : ''}
    ${errLine('fallback')}${p.engine ? '<div class="row"><button type="button" class="btn sm primary" data-fb-add>Add</button></div>' : ''}</section>`;
}

// Saves a job's AI once its engine and model go together: picking an engine
// also picks one of its models, so a pair of two vendors is never written.
async function saveRole(table) {
  const where = `role-${table}`;
  const job = JOBS.find((j) => j[1] === table);
  const r = SU.routes.find((x) => x.role === job[0]);
  const p = picked(where, { engine: r.engine, model: r.model, effort: r.effort || '' });
  const model = p.model.trim();
  if (!model) return redrawRow(where, false);
  const keys = [`roles.${table}.effort`, `budget.${table}.effort`];
  const effort = p.engine !== 'claude' || p.effort === (r.effort || '') ? []
    : p.effort ? [setArgs(keys.find(isSet) || keys[0], p.effort)] : keys.filter(isSet).map(unsetArgs);
  const cmds = [...(p.engine !== r.engine || model !== r.model ? routeArgs(table, p.engine, model) : []), ...effort];
  const kept = SU.pick[where];
  delete SU.pick[where];
  if (!await saveAll(where, cmds)) { SU.pick[where] = kept; await draw(true); }
}
// `engine:model` in one setting decides both. An `engine` already in the
// file is kept in step, so the file never says two things.
function routeArgs(table, engine, model) {
  return [setArgs(`roles.${table}.model`, `${engine}:${model}`),
    ...(isSet(`roles.${table}.engine`) ? [setArgs(`roles.${table}.engine`, engine)] : [])];
}

async function quickSetup() {
  const el = document.getElementById('quick-engine');
  const engine = el.value;
  const p = picked('quick', { engine, model: firstModel(engine, '') });
  const model = p.model.trim();
  const mix = engine === 'claude' && !model && !p.other;
  if (!mix && !model) return refuse('quick', 'Pick a model, or type its name.');
  const cmds = JOBS.flatMap(([, table, , , , claude]) => routeArgs(table, engine, mix ? claude : model));
  SU.pick = {};
  if (await saveAll('quick', cmds)) resetRows();
}
// Every row again from what hall says.
function resetRows() {
  S.hash = null;
  return draw();
}

// ------------------------------------------------------------------ limits

function limitsStep() {
  const row = (key) => (entry(key) ? setRow(entry(key)) : '');
  const perRun = (what, word2) => JOBS.map(([role, table, name]) => {
    const keys = [`roles.${table}.${what}`, `budget.${table}.${what}`];
    const from = entry(keys.find(isSet) || keys[1]);
    if (!from) return '';
    const base = keys[1];
    return `<div class="set-row" data-key="${esc(base)}"><div class="set-what"><label for="${fid(base)}"><b>${esc(name)}</b></label> ${savedMark(base)}<div class="help">${esc(word2)}</div></div>
      <div class="set-ctl">${limitControl(from, keys)}${errLine(base)}</div></div>`;
  }).join('');
  return section('Spending', row('budget.daily') + row('budget.per_item'), 'Tokens are the units AI models count: more work uses more tokens.')
    + section('Each run, in dollars', perRun('max_usd', 'One run stops when it has cost this much.'), 'A run is one turn of work, such as one review. Claude and the API-key engines stop at this amount; Antigravity, Codex, Gemini and OpenCode are held only by the daily and per-item limits and the time below.')
    + section('Each run, in time', perRun('timeout', 'One run is stopped after this long.'))
    + section('Waiting', row('gates_timeout') + row('stuck_after'));
}

// ----------------------------------------------------------- all and system

const groupOf = (e) => (e.key.includes('.') ? e.key.split('.')[0] : 'general');
function allBody() {
  const q = SU.q.trim().toLowerCase();
  const hit = (e) => !q || `${e.key} ${labelOf(e)} ${word(e).help || ''} ${e.help || ''}`.toLowerCase().includes(q);
  const shown = SU.entries.filter(hit);
  const groups = [...new Set(shown.map(groupOf))].sort((a, b) => (b === 'general') - (a === 'general') || a.localeCompare(b));
  return groups.map((g) => {
    const rows = shown.filter((e) => groupOf(e) === g);
    return `<details class="card" data-key="group-${esc(g)}${q ? '-found' : ''}" ${q || g === SU.group ? 'open' : ''}><summary><b>${esc(cap(g))}</b> <span class="small muted">${rows.length} setting${rows.length === 1 ? '' : 's'}</span></summary>
      ${rows.map((e) => setRow(e, { names: true })).join('')}</details>`;
  }).join('') || '<div class="empty">Nothing matches.</div>';
}

async function systemStep() {
  const [daemon, ext] = await Promise.all([hall(['daemon', 'status']), hall(['extensions'])]);
  const doctor = SU.doctor || {};
  const dm = daemon.reply || {};
  const paused = dm.state && dm.state.paused;
  const checks = (doctor.reply && doctor.reply.checks) || [];
  // Keep setup on the Fix it path so it refreshes both System and Engines.
  const repairs = new Set(checks.map(c => c.fix).filter(cmd => cmd?.startsWith('hall setup ') && runnable(cmd)));
  const next = (doctor.reply?.next || []).filter(a => !repairs.has(typeof a === 'string' ? a : a.command));
  const exts = (ext.reply && ext.reply.extensions) || [];
  return `<section class="card"><h2>Daemon</h2><p class="small muted" style="margin:0">The background program that reviews, fixes and ships.</p>
      <div class="row"><span class="dot ${dm.running ? (paused ? 'warn' : 'ok') : 'stop'}"></span><b>${dm.running ? (paused ? 'Paused' : 'Running') : 'Stopped'}</b>
        <span class="small muted">${paused ? esc(paused.reason || '') + (paused.until ? ' until ' + esc(clock(paused.until)) : '') : dm.state && dm.state.pid ? 'pid ' + esc(dm.state.pid) : ''}</span></div>
      <div class="small muted">${(dm.repos || []).length} repos · ${dm.at_login ? 'starts at login' : 'not started at login'}</div>
      <div class="row">${dm.running ? '<button type="button" class="btn" data-run="hall daemon stop">Stop</button>' : '<button type="button" class="btn primary" data-run="hall daemon start">Start</button>'}
        ${paused ? '<button type="button" class="btn" data-run="hall daemon resume">Lift the pause</button>' : ''}
        ${dm.at_login ? '<button type="button" class="btn" data-run="hall daemon stop --at-login">Don\'t start at login</button>' : '<button type="button" class="btn" data-run="hall daemon start --at-login">Start at login</button>'}</div></section>
    <section class="card"><div class="row"><h2 class="grow">Health checks</h2><button type="button" class="btn sm" data-doctor>${SU.doctor ? 'Check again' : 'Run checks'}</button></div>
      ${failure(doctor, 'hall doctor')}
      ${checks.map((c) => `<div class="small" style="display:grid;grid-template-columns:16px minmax(0,1fr);gap:4px 6px;overflow-wrap:anywhere">
        <span style="color:var(${c.ok ? '--ok' : '--stop'})">${c.ok ? '✓' : '✗'}</span>
        <div><b>${esc(c.name)}</b> <span class="muted">${esc(c.detail)}</span>
        ${c.fix ? `<div class="row" style="margin-top:4px">${runnable(c.fix) ? `<button type="button" class="btn sm" data-fix="${esc(c.fix)}">Fix it</button>` : ''}<code>${esc(c.fix)}</code></div>` : ''}</div></div>`).join('')}
      ${doctor.reply && doctor.reply.healthy === false ? `<div class="row">${actions(next, { sm: true })}</div>` : ''}</section>
    <section class="card"><h2>Extensions</h2>${exts.map((x) => `<div class="small"><b>${esc(x.name)}</b> · ${esc(x.credit)}</div>
      <div class="row">${(x.roles || []).map((r) => `<label class="check small"><input type="checkbox" ${r.on ? 'checked' : ''}
        data-toggle="${esc(command(['extensions', r.on ? 'disable' : 'enable', x.id, '--role', r.role]))}">${esc(r.role)}</label>`).join('')}</div>`).join('') || '<div class="empty">None.</div>'}</section>
    <section class="card"><h2>Index</h2><p class="small muted" style="margin:0">A fast copy of the records. Rebuild it if a page looks out of date.</p>
      <div class="row"><button type="button" class="btn" data-run="hall reindex">Rebuild it</button></div></section>`;
}

// -------------------------------------------------------------------- page

// `#/settings/<step>`; `#/settings/all/<group>` opens one group.
async function settings(step = 'engines', group) {
  if (SU.repo !== S.repo) resetSetup(S.repo);
  const pages = [...SETUP_STEPS, ...MORE];
  if (!pages.some(([id]) => id === step)) [step, group] = ['all', step];
  SU.group = group;
  if (SU.step !== step) Object.assign(SU, { step, err: {}, mode: {}, saved: null });
  const [cfg, roles] = await Promise.all([hall(['config', 'list']),
    step === 'engines' || step === 'roles' ? hall(['engines', 'roles']) : null]);
  SU.entries = (cfg.reply && cfg.reply.entries) || [];
  if (roles) SU.routes = (roles.reply && roles.reply.roles) || [];
  const at = SETUP_STEPS.findIndex(([id]) => id === step);
  const [, title, about] = pages.find(([id]) => id === step);
  let body;
  if (errorOf(cfg)) body = failure(cfg, 'hall config list');
  else if (roles && errorOf(roles)) body = failure(roles, 'hall engines roles');
  else if (step === 'engines') body = enginesStep();
  else if (step === 'roles') body = rolesStep();
  else if (step === 'limits') body = limitsStep();
  else if (step === 'all') body = `<input id="set-search" type="search" placeholder="Search settings" aria-label="Search settings" value="${esc(SU.q)}"><div id="set-all" class="stack">${allBody()}</div>`;
  else if (step === 'system') body = await systemStep();
  else {
    body = STEP_KEYS[step].map(([t, keys, about = '']) => section(t, about + keys.map(entry).filter(Boolean).map((e) => setRow(e)).join(''))).join('');
    if (step === 'notify') body += '<div class="row" data-key="notify-test"><button type="button" class="btn" data-run="hall notify test">Send a test</button></div>';
  }
  const link = ([id, name], i, more) => `<a href="#/settings/${id}" class="${id === step ? 'on' : ''}" ${id === step ? 'aria-current="step"' : ''}>${more ? '' : `<span class="num">${i + 1}</span>`}${esc(name)}</a>`;
  const file = (cfg.reply && ((step === 'notify' && cfg.reply.notify_file) || cfg.reply.repo_file)) || '';
  return head(at >= 0 ? `Setup · step ${at + 1} of ${SETUP_STEPS.length}` : 'Settings', title) + `
    <nav class="wizard" aria-label="Setup steps">${SETUP_STEPS.map((s, i) => link(s, i)).join('')}<span class="grow"></span>${MORE.map((s, i) => link(s, i, true)).join('')}</nav>
    <p class="muted" style="margin:0" data-key="about-${step}">${esc(about)}</p>
    <div class="stack setup" data-key="step-${step}">${body}</div>
    ${at >= 0 ? `<div class="row wizard-foot" data-key="foot-${step}">${at > 0 ? `<a class="btn" href="#/settings/${SETUP_STEPS[at - 1][0]}">Back</a>` : ''}<span class="grow small muted">Each change is saved by itself${file ? `, in <span class="mono">${esc(file)}</span>` : ''}.</span>
      ${at < SETUP_STEPS.length - 1 ? `<a class="btn primary" href="#/settings/${SETUP_STEPS[at + 1][0]}">Next: ${esc(SETUP_STEPS[at + 1][1])}</a>` : '<a class="btn primary" href="#/floor">Finish</a>'}</div>` : ''}`;
}

document.addEventListener('click', async (ev) => {
  const b = ev.target.closest('button');
  if (!b || !$('#main').contains(b)) return;
  const d = b.dataset;
  if ('doctor' in d) {
    const repo = SU.repo;
    const result = await hall(['doctor']);
    if (SU.repo === repo) {
      SU.doctor = result;
      await draw(true);
    }
  } else if ('fix' in d) {
    const repo = SU.repo;
    const fixed = await run(d.fix, { button: b, noRefresh: true });
    if (!fixed || errorOf(fixed) || SU.repo !== repo) return;
    if (d.fix.startsWith('hall setup ')) {
      // Discard in-flight results too. Recheck when Engines next opens.
      SU.checking = new Set();
      SU.checks = null;
      SU.checkErr = null;
      delete SU.setupErr[d.fix.slice('hall setup '.length)];
    }
    // The checks on screen are from before the fix.
    const result = await hall(['doctor']);
    if (SU.repo === repo) {
      SU.doctor = result;
      await draw(true);
    }
  } else if ('check' in d) {
    const going = checkEngines(d.check);
    await draw(true);
    await going;
  } else if ('setupEngine' in d) {
    await setupEngine(d.setupEngine);
  } else if ('useEngine' in d) {
    if (await saveAll(`engine-${d.useEngine}`, [['set', '--user', `tools.${d.useEngine}`, '--', d.path]])) await checkEngines(d.useEngine);
  } else if ('reset' in d) {
    await saveAll(d.reset, [unsetArgs(d.reset)], 'Back to the default');
  } else if ('roleReset' in d) {
    const keys = ['model', 'engine', 'effort', 'tier'].map((k) => `roles.${d.roleReset}.${k}`).filter(isSet);
    delete SU.pick[`role-${d.roleReset}`];
    await saveAll(`role-${d.roleReset}`, keys.map(unsetArgs), 'Back to the default');
  } else if ('quick' in d) {
    await quickSetup();
  } else if ('fbAdd' in d) {
    const p = picked('fallback', {});
    if (!p.model.trim()) { await refuse('fallback', 'Pick a model, or type its name.'); return; }
    const spec = `${p.engine}:${p.model.trim()}`;
    const now = entry('engines.fallback').value || [];
    if (now.includes(spec)) { await refuse('fallback', 'That one is already in the list.'); return; }
    if (await saveAll('fallback', [setArgs('engines.fallback', JSON.stringify([...now, spec]))])) { delete SU.pick.fallback; await redrawRow('fallback', true); }
  } else if ('fbRemove' in d) {
    const gone = (entry('engines.fallback').value || [])[Number(d.fbRemove)];
    await saveAll('fallback', () => {
      const left = (entry('engines.fallback').value || []).filter((f) => f !== gone);
      return [left.length ? setArgs('engines.fallback', JSON.stringify(left)) : unsetArgs('engines.fallback')];
    });
  } else if ('topic' in d) {
    const bytes = crypto.getRandomValues(new Uint8Array(8));
    const topic = [...bytes].map((b) => b.toString(16).padStart(2, '0')).join('');
    await saveAll('notify.phone', [setArgs('notify.phone', `ntfy://ntfy.sh/hallmark-${topic}`)]);
  }
});

document.addEventListener('input', (ev) => {
  const el = ev.target;
  if (el.id === 'set-search') { SU.q = el.value; patch($('#set-all'), allBody()); return; }
  // A typed model is kept as it's typed, and saved when it's finished.
  if (el.dataset.part === 'typed') {
    SU.pick[el.dataset.pick] = Object.assign({}, SU.pick[el.dataset.pick], { model: el.value, other: true });
  }
});

// A typed setting is saved when it's finished: on leaving the field, or on
// Enter. Never at each key, because the daemon reads the file as it is.
async function saveText(el) {
  const e = entry(el.dataset.text);
  const text = el.value.trim();
  if (text === el.defaultValue.trim()) {
    if (SU.err[e.key]) { delete SU.err[e.key]; await redrawRow(e.key, true); }
    return;
  }
  const list = e.kind === 'list' || Array.isArray(e.value);
  const none = e.default == null || (Array.isArray(e.default) && !e.default.length);
  const ok = !text && !word(e).blank && (!list || none)
    ? await saveAll(e.key, [unsetArgs(e.key)], 'Back to the default')
    : await saveAll(e.key, [setArgs(e.key, list ? listValue(e.key, text) : text)]);
  if (ok) el.defaultValue = el.value;
}

// The number and its unit are one value: `box` holds both.
async function saveAmount(box) {
  const { amount: key, now } = box.dataset;
  const kind = limitKind(key);
  const u = document.getElementById(`${fid(key)}-u`);
  const typed = document.getElementById(`${fid(key)}-n`).value;
  if (!typed.trim()) {
    // A cleared amount goes back to the default; a field that showed none
    // was not cleared.
    if (now) await saveAll(key, () => box.dataset.keys.split(' ').filter(isSet).map(unsetArgs), 'Back to the default');
    else if (SU.err[key]) { delete SU.err[key]; await redrawRow(key, false); }
    return;
  }
  const v = amountValue(kind, typed, u.value || u.dataset.unit);
  if (v == null) { await refuse(key, kind === 'time' ? 'Type a whole number above zero.' : 'Type a number above zero.'); return; }
  if (v === now) {
    if (SU.err[key]) { delete SU.err[key]; await redrawRow(key, false); }
    return;
  }
  await saveAll(key, () => [setArgs(box.dataset.keys.split(' ').find(isSet) || key, v)]);
}

document.addEventListener('focusout', (ev) => {
  // A field that a redraw takes away isn't one someone left.
  if (SU.patching) return;
  const box = ev.target.closest && ev.target.closest('[data-amount]');
  if (box && box.isConnected && !box.contains(ev.relatedTarget)) saveAmount(box);
});

document.addEventListener('keydown', (ev) => {
  const el = ev.target;
  if (!el.dataset || !$('#main').contains(el)) return;
  const box = el.closest('[data-amount]');
  const typed = el.dataset.text || el.dataset.part === 'typed' || (box && el.tagName === 'INPUT');
  if (!typed) return;
  if (ev.key === 'Escape') {
    // Back to what is saved.
    el.value = el.defaultValue;
    if (box) {
      for (const o of box.querySelectorAll('option')) o.selected = o.defaultSelected;
      if (SU.err[box.dataset.amount]) {
        delete SU.err[box.dataset.amount];
        redrawRow(box.dataset.amount, false);
      }
    }
    if (el.dataset.part === 'typed') {
      SU.pick[el.dataset.pick] = Object.assign({}, SU.pick[el.dataset.pick], { model: el.value });
      if (SU.err[el.dataset.pick]) {
        delete SU.err[el.dataset.pick];
        redrawRow(el.dataset.pick, false);
      }
    }
    if (el.dataset.text) saveText(el);
    el.blur();
  } else if (ev.key === 'Enter' && el.tagName === 'INPUT') {
    if (box) {
      ev.preventDefault();
      saveAmount(box);
    } else if (el.dataset.text) {
      ev.preventDefault();
      saveText(el);
    } else if (el.dataset.part === 'typed' && el.dataset.pick.startsWith('role-')) {
      ev.preventDefault();
      saveRole(el.dataset.pick.slice(5));
    }
  }
  // In a list textarea, Enter adds a line and blur saves.
});

document.addEventListener('change', async (ev) => {
  const el = ev.target;
  const d = el.dataset;
  if (d.text) {
    await saveText(el);
  } else if (el.closest('[data-amount]')) {
    if (el.tagName === 'SELECT') await saveAmount(el.closest('[data-amount]'));
  } else if (d.switch) {
    await saveAll(d.switch, [setArgs(d.switch, String(el.checked))]);
  } else if (d.choice) {
    if (el.value) await saveAll(d.choice, [setArgs(d.choice, el.value)]);
  } else if (d.route) {
    const on = [...document.querySelectorAll(`#main input[data-route="${CSS.escape(d.route)}"]:checked`)].map((x) => x.value);
    await saveAll(d.route, [setArgs(d.route, JSON.stringify(on))]);
  } else if (d.limit) {
    const keys = d.keys.split(' ');
    if (el.value === 'custom') {
      SU.mode[d.limit] = 'custom';
      delete SU.err[d.limit];
      await draw(true);
      const n = document.getElementById(`${fid(d.limit)}-n`);
      if (n) n.focus();
    } else if (el.value === 'none') {
      await saveAll(d.limit, [setArgs(keys.find(isSet) || d.limit, 'none')]);
    } else {
      await saveAll(d.limit, keys.filter(isSet).map(unsetArgs), 'Back to the default');
    }
  } else if (d.pick) {
    const p = Object.assign({}, SU.pick[d.pick]);
    if (d.part === 'typed') {
      Object.assign(p, { model: el.value, other: true });
    } else if (d.part === 'engine') {
      const job = JOBS.find((j) => `role-${j[1]}` === d.pick);
      Object.assign(p, { engine: el.value, model: firstModel(el.value, job ? job[5] : d.pick === 'quick' ? '' : 'opus'), other: false });
    } else if (d.part === 'model') {
      p.other = el.value === '*other';
      p.model = p.other ? '' : el.value;
    } else {
      p.effort = el.value;
    }
    SU.pick[d.pick] = p;
    delete SU.err[d.pick];
    if (d.pick.startsWith('role-')) await saveRole(d.pick.slice(5));
    else await redrawRow(d.pick, false);
  }
});
