// Run the page up to boot, with its real event listeners and a fake web API.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const events = {};
const elements = {};
const location = { hash: '#/welcome' };
const calls = [];
let running = false;
let attempts = 0;
let poll;
const page = vm.createContext({
  location,
  document: {
    addEventListener(name, fn) { events[name] = fn; },
    querySelector(sel) { return elements[sel] ||= {}; },
  },
  window: { addEventListener() {} },
  setInterval(fn, ms) { if (ms === 500) poll = fn; },
});
const js = fs.readFileSync('src/web/assets/app.js', 'utf8');
// index.html loads settings.js first: app.js names its view at the top level.
vm.runInContext(fs.readFileSync('src/web/assets/settings.js', 'utf8'), page);
vm.runInContext(js.slice(0, js.lastIndexOf('(async () => {')), page);
const S = vm.runInContext('S', page);
const projects = ['/a', '/b'].map(path => ({
  path, registered: true, state: 'planned',
  plan: { id: 'P-0001', state: 'proposed', stories: [{ n: 1, title: path }] },
}));
Object.assign(S, { token: 'test', repo: '/a', repos: projects });
page.api = async (url, body) => {
  if (url === '/api/welcome') return JSON.parse(JSON.stringify(projects[0]));
  assert.equal(url, '/api/run');
  const { repo, args } = JSON.parse(JSON.stringify(body));
  calls.push([repo, ...args]);
  const plan = projects[0].plan;
  if (args[0] === 'answer') {
    plan.stories.find(s => s.question.qid === args[1]).question.answer = args[3];
  }
  if (args[1] === 'again') {
    if (++attempts === 1) {
      plan.replan_failed = ['busy'];
      return { exit: 1, reply: { error: { code: 'BUSY', message: 'busy' } } };
    }
    projects[0].state = 'replanning';
  }
  if (args[0] === 'daemon') {
    if (args[1] === 'start') running = true;
    return { exit: 0, reply: { running } };
  }
  return { exit: 0, reply: {} };
};
page.toast = page.checkUpdate = page.draw = () => {};
page.rail = page.feed = () => {};

function click(selector, dataset) {
  const target = { dataset, closest: sel => sel === selector ? target : null };
  return events.click({ target, preventDefault() {} });
}

(async () => {
  assert.match(await page.welcome(), /data-welcome-apply="P-0001"/);
  // The old buttons are still visible while the new selection loads.
  await events.change({ target: { id: 'repo', value: '/b' } });
  await click('[data-welcome-apply]', { welcomeApply: 'P-0001' });
  assert.equal(location.hash, '#/welcome');
  assert(!calls.some(([repo, cmd]) => repo === '/b' && cmd === 'plan'));
  await click('[data-welcome-replan]', { welcomeReplan: 'P-0001' });
  await click('[data-answer]', { qid: 'Q-1', answer: 'Email' });
  assert(!calls.some(([repo, cmd]) => repo === '/b' && cmd === 'plan'));
  assert(!calls.some(([repo, cmd]) => repo === '/b' && cmd === 'answer'));

  S.repo = '/a';
  calls.length = 0;
  const plan = projects[0].plan;
  plan.held = [{ questions: ['Q-1', 'Q-2'] }];
  plan.stories = ['Q-1', 'Q-2'].map(qid => ({
    question: { qid, text: qid, options: ['Email', 'Link'] },
  }));
  let html;
  page.draw = async () => { html = await page.welcome(); };
  await page.draw();
  await click('[data-answer]', { qid: 'Q-1', answer: 'Email' });
  assert.deepEqual(calls, [['/a', 'answer', 'Q-1', '--', 'Email']]);
  page.FormData = class { get() { return '  --custom <value>  '; } };
  const form = { dataset: { form: 'answer', qid: 'Q-2' }, querySelector: () => null };
  await events.submit({ target: { closest: () => form }, preventDefault() {} });
  await new Promise(setImmediate);
  assert.deepEqual(calls.slice(1), [
    ['/a', 'answer', 'Q-2', '--', '--custom <value>'],
    ['/a', 'plan', 'again', 'P-0001'],
  ]);
  assert.match(html, /Updating the plan failed/);
  assert.match(html, /data-welcome-replan="P-0001"/);
  await click('[data-welcome-replan]', { welcomeReplan: 'P-0001' });
  await new Promise(setImmediate);
  assert.deepEqual(calls[3], ['/a', 'plan', 'again', 'P-0001']);
  S.welcome = null;
  await page.draw();
  assert.match(html, /Updating the plan with your answers/);
  projects[0] = { ...projects[0], state: 'planned', plan: { ...plan, held: [], stories: [] } };
  poll();
  await new Promise(setImmediate);
  assert.match(html, /data-welcome-apply/);
  assert.equal(calls.length, 4);

  location.hash = '#/floor';
  page.draw = () => {};
  S.ticks = 1; // The next shell refresh would normally reuse the cached status.
  S.daemon = { running: false };
  page.chips();
  const chip = elements['#daemon-chip'];
  const start = chip.innerHTML.match(/data-run="(hall daemon start)"/);
  assert(start);
  await click('[data-run]', { run: start[1] });
  await new Promise(setImmediate);
  assert.match(chip.innerHTML, /Daemon running/);
  assert.deepEqual(calls.filter(c => c[1] === 'daemon'), [
    ['/a', 'daemon', 'start'], ['/a', 'daemon', 'status'],
  ]);

  const retry = { created: false, plan: { id: 'P-0001', state: 'proposed' } };
  assert.equal(page.said(retry), 'Updated P-0001');
})().catch(e => { console.error(e); process.exitCode = 1; });
