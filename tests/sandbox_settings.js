// The sandbox part of Settings, drawn by the page's own code from real
// `hall config list` replies: argv[2] is a file with { defaults, changed }.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');

const replies = JSON.parse(fs.readFileSync(process.argv[2], 'utf8'));
const page = vm.createContext({
  location: { hash: '#/settings/automation' },
  document: { addEventListener() {}, querySelector() { return {}; } },
  window: { addEventListener() {} },
  setInterval() {},
});
vm.runInContext(fs.readFileSync('src/web/assets/settings.js', 'utf8'), page);
const js = fs.readFileSync('src/web/assets/app.js', 'utf8');
vm.runInContext(js.slice(0, js.lastIndexOf('(async () => {')), page);
vm.runInContext('S', page).repo = '/a';

const draw = async (reply) => {
  page.api = async () => ({ exit: 0, reply: JSON.parse(JSON.stringify(reply)) });
  return page.settings('automation');
};
const unescape = (s) => s.replace(/&quot;/g, '"').replace(/&#39;/g, "'").replace(/&amp;/g, '&');
const words = (html) => unescape(html.replace(/<[^>]*>/g, ' ')).replace(/\s+/g, ' ');
const sandboxOf = (html) => html.split('<section').find((s) => s.includes('data-key="sec-The sandbox"')).split('</section>')[0];
const rowsOf = (html) => Object.fromEntries(html.split('<div class="set-row"').slice(1)
  .map((r) => [r.match(/data-key="([^"]+)"/)[1], r]));

const KEYS = ['allow_write', 'allow_read', 'deny_read', 'domains', 'unix_sockets', 'local_binding', 'remove_env', 'private_caches'];

(async () => {
  const html = sandboxOf(await draw(replies.defaults));
  const rows = rowsOf(html);

  // One place: the mode and every other setting, under the description.
  assert.deepEqual(Object.keys(rows).sort(), ['mode', ...KEYS].map((k) => `sandbox.${k}`).sort());
  assert(words(rows['sandbox.mode']).includes('Keep AI commands in a sandbox'));
  const about = words(html.slice(0, html.indexOf('<div class="set-row"')));
  for (const w of ['working copy', 'temp folder', 'git directory', 'hosts and sockets you list',
    'does not cover', 'project checks', 'claude -p', 'run as you, outside the sandbox',
    'first item only with Claude, in its sandbox', 'no setting changes that']) {
    assert(about.includes(w), `${w}: ${about}`);
  }

  // The link opens the section, whose heading a test in web.rs checks.
  const link = html.match(/<a [^>]*href="([^"]*configuration\.md[^"]*)"/);
  assert(link[1].startsWith('https://github.com/tiagocolombo/hallmark/'));
  assert(link[1].endsWith('/docs/configuration.md#the-sandbox'), link[1]);

  // Plain labels, never the key's name, and defaults as hall reports them.
  const list = (key) => replies.defaults.entries.find((e) => e.key === `sandbox.${key}`).default.join(', ');
  const defaults = {
    allow_write: 'none', domains: 'none', unix_sockets: 'none', local_binding: 'on', private_caches: 'off',
    allow_read: list('allow_read'), deny_read: list('deny_read'), remove_env: list('remove_env'),
  };
  assert(defaults.deny_read.includes('~/.ssh'));
  const says = {
    allow_write: ['Opens', 'write'],
    allow_read: ['Opens', 'run programs', 'never lets them write'],
    deny_read: ['Closes', 'Still applies when the sandbox is off'],
    domains: ['Opens', 'none, commands reach no host'],
    unix_sockets: ['Opens', 'socket'],
    local_binding: ['listen on this computer'],
    remove_env: ['removed', 'Still applies when the sandbox is off'],
    private_caches: ['the item’s own folder', 'shared caches'],
  };
  for (const key of KEYS) {
    const row = rows[`sandbox.${key}`];
    const text = words(row);
    const label = words(row.match(/<label[^>]*><b>(.*?)<\/b>/)[1]);
    assert(!label.includes('_') && !label.toLowerCase().includes(key.replace('_', ' ')), label);
    assert(text.includes(`Default: ${defaults[key]}`), `${key}: ${text}`);
    for (const w of says[key]) assert(text.includes(w), `${key} doesn't say "${w}": ${text}`);
    assert.equal(text.includes('A list you set replaces the default'), ['allow_read', 'deny_read', 'remove_env'].includes(key), key);
    // Changed as any other setting: a list, or a switch.
    const how = ['local_binding', 'private_caches'].includes(key) ? 'data-switch' : 'data-text';
    assert(row.includes(`${how}="sandbox.${key}"`), key);
  }

  // Only what loosens the sandbox warns.
  const warned = Object.keys(rows).filter((k) => rows[k].includes('class="set-warn"')).sort();
  assert.deepEqual(warned, ['sandbox.allow_write', 'sandbox.domains', 'sandbox.mode']);
  const risk = (key) => words(rows[key].match(/<div class="set-warn">(.*?)<\/div>/)[1]);
  assert.match(risk('sandbox.mode'), /“Never”.*delete/);
  assert.match(risk('sandbox.allow_write'), /delete/);
  assert.match(risk('sandbox.domains'), /send/);

  // What is set now.
  const changed = rowsOf(sandboxOf(await draw(replies.changed)));
  assert.match(changed['sandbox.allow_write'], /<textarea[^>]*>~\/\.cache\/nix<\/textarea>/);
  assert.match(changed['sandbox.domains'], /<textarea[^>]*>crates\.io\nstatic\.crates\.io<\/textarea>/);
  assert.match(changed['sandbox.mode'], /<option value="off" selected>/);
  assert.doesNotMatch(changed['sandbox.local_binding'], /checked/);

  // A setting this hall doesn't have gets no row.
  const without = { ...replies.defaults, entries: replies.defaults.entries.filter((e) => e.key !== 'sandbox.private_caches') };
  const fewer = rowsOf(sandboxOf(await draw(without)));
  assert.equal(fewer['sandbox.private_caches'], undefined);
  assert.equal(Object.keys(fewer).length, KEYS.length);
})().catch((e) => { console.error(e); process.exitCode = 1; });
