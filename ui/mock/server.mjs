// A stand-in for `hersir-slim serve`, for building the chat page against.
// It implements docs/api.md with canned data and nothing else. Node only, no dependencies.
//
//   node mock/server.mjs            listens on 127.0.0.1:8787 and prints the address to open
//   PORT=9000 MOCK_TOKEN=abc node mock/server.mjs
//   MOCK_SCENARIO=empty|stress      other canned data
//   MOCK_SPEED=30                   milliseconds between streamed pieces
//   MOCK_THINK=1400                 milliseconds before the Chief's first word (the real CLI takes 3 to 10 seconds)
//
// Outside docs/api.md there is one extra call, for the screenshot script only:
//   POST /__mock/reset { "scenario": "default" | "empty" | "stress" }

import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const DIST = path.join(HERE, '..', 'dist');
const MIN = 60_000;
const HOUR = 60 * MIN;

const CSP =
  "default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'";

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.json': 'application/json',
  '.map': 'application/json',
  '.ico': 'image/x-icon',
};

// ---------------------------------------------------------------- canned data

const SWITCHES = { testing: true, pentest: false, sub_agents: true, pull_requests: true, merge: false, issues: false };

// What the program gives for Claude Code: four current models by short name, then older ones by full id.
const FIVE = ['low', 'medium', 'high', 'xhigh', 'max'];
const THREE = ['low', 'medium', 'high'];

function providers() {
  return [
    {
      id: 'claude', name: 'Claude', found: true, usable: true, note: null,
      models: [
        { value: 'opus', name: 'Opus 5.5', description: 'Most capable, for hard problems', efforts: FIVE },
        { value: 'fable', name: 'Fable 5.2', description: 'Long, careful work across many files', efforts: FIVE },
        { value: 'sonnet', name: 'Sonnet 5.5', description: 'Fast and capable, for everyday work', efforts: THREE },
        { value: 'haiku', name: 'Haiku 5.5', description: 'Fastest, for small tasks', efforts: [] },
        { value: 'claude-fable-5-1', name: 'Fable 5.1', description: '', efforts: FIVE },
        { value: 'claude-opus-5', name: 'Opus 5', description: '', efforts: FIVE },
        { value: 'claude-sonnet-5', name: 'Sonnet 5', description: '', efforts: THREE },
        { value: 'claude-opus-4-8', name: 'Opus 4.8', description: '', efforts: FIVE },
        { value: 'claude-opus-4-7', name: 'Opus 4.7', description: '', efforts: THREE },
        { value: 'claude-sonnet-4-6', name: 'Sonnet 4.6', description: '', efforts: THREE },
        { value: 'claude-opus-4-5-20251101', name: 'Opus 4.5', description: '', efforts: THREE },
        { value: 'claude-sonnet-4-5-20250929', name: 'Sonnet 4.5', description: '', efforts: [] },
        { value: 'claude-haiku-4-5-20251001', name: 'Haiku 4.5', description: '', efforts: [] },
      ],
    },
    { id: 'codex', name: 'Codex', found: true, usable: false, note: 'Not signed in. Run `codex login`.', models: [] },
    { id: 'grok', name: 'Grok Build', found: true, usable: false, note: 'Not in this version yet', models: [] },
    { id: 'opencode', name: 'OpenCode', found: true, usable: false, note: 'Not in this version yet', models: [] },
  ];
}

const SKETCH_SVG = `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="420" viewBox="0 0 640 420">
<rect width="640" height="420" fill="#f3f4f6"/>
<rect x="40" y="36" width="560" height="348" rx="14" fill="#fff" stroke="#cfd3da"/>
<rect x="68" y="66" width="180" height="16" rx="4" fill="#1c1e23"/>
<g fill="#cfd3da"><rect x="68" y="118" width="300" height="10" rx="3"/><rect x="68" y="158" width="260" height="10" rx="3"/><rect x="68" y="198" width="320" height="10" rx="3"/></g>
<g fill="#8b909b"><rect x="492" y="118" width="80" height="10" rx="3"/><rect x="508" y="158" width="64" height="10" rx="3"/><rect x="484" y="198" width="88" height="10" rx="3"/></g>
<rect x="68" y="244" width="504" height="1" fill="#e4e6ea"/>
<rect x="68" y="276" width="90" height="14" rx="4" fill="#1c1e23"/>
<rect x="452" y="270" width="120" height="26" rx="6" fill="#3457a6"/>
<rect x="68" y="326" width="200" height="10" rx="3" fill="#cfd3da"/>
</svg>`;

function historyDefault(now) {
  const y = now - 21 * HOUR; // yesterday afternoon
  const t = now - 3 * HOUR; // earlier today
  const rows = [
    [y, 'user', 'Add ~/Herd/shop-web'],
    [y + 4_000, 'note', 'shop-web added'],
    [y + 9_000, 'chief', 'Added **shop-web** from `git@github.com:acme/shop-web.git`. It has no `hersir.md` yet, so the defaults apply: testing on, pentest off.'],
    [y + 2 * MIN, 'user', 'Add shop-api and the website too, they are in the same folder'],
    [y + 2 * MIN + 5_000, 'note', 'shop-api added'],
    [y + 2 * MIN + 6_000, 'note', 'website added'],
    [y + 2 * MIN + 14_000, 'chief', [
      'Both added. This is how the three are set up:',
      '',
      '| Project | Testing | Pentest | Pull requests | Merge |',
      '|---|---|---|---|---|',
      '| shop-web | on | off | on | off |',
      '| shop-api | on | on | on | off |',
      '| website | on | off | on | off |',
      '',
      'shop-api has pentest on in its `hersir.md`. Tell me if you want that changed and I will give its coordinator a small job for it.',
    ].join('\n')],
    [y + 6 * MIN, 'user', '@website the footer links on the pricing page are broken, fix them'],
    [y + 6 * MIN + 8_000, 'chief', "Passed on to website. I'll tell you when it's tested."],
    [y + 19 * MIN, 'chief', [
      'website is done, on branch `hersir/footer-links`.',
      '',
      '- Commit `4f2c9a1` passed testing. Pentest is off.',
      '- Four links pointed at the old `/plans` path; they now use the route helper.',
      '- Pull request: [#48 Fix footer links on pricing](https://github.com/acme/website/pull/48)',
    ].join('\n')],
    [y + 31 * MIN, 'user', 'merged it'],
    [y + 31 * MIN + 30_000, 'note', 'website: “Fix footer links” is merged'],
    [y + 33 * MIN, 'user', 'what did that cost?'],
    [y + 33 * MIN + 7_000, 'chief', [
      'For website, yesterday:',
      '',
      '| Role | Time | Tokens in | Tokens out | Cost |',
      '|---|---:|---:|---:|---:|',
      '| Coordinator | 9 min | 410k | 21k | $1.08 |',
      '| Tester | 3 min | 96k | 4k | $0.22 |',
      '',
      'My own part was under a cent. Open **Usage** in the side strip for other periods.',
    ].join('\n')],

    [t, 'user', '@shop-api totals should be in one currency, like in this sketch. Which options do we have?', [{ id: 'u1', name: 'totals-sketch.svg', kind: 'image', url: '/api/uploads/u1' }]],
    [t + 9_000, 'chief', "Asked shop-api's coordinator to look at how totals are built today. Back in a few minutes."],
    [t + 6 * MIN, 'chief', [
      '## Totals in one currency',
      '',
      'The coordinator read `src/totals.ts` and the checkout flow. Three ways to do it:',
      '',
      '1. **Convert when the order is placed.** One rate per order, stored with it. Totals never change afterwards.',
      '2. **Convert when the total is shown.** Always today’s rate, but an old order shows a different total each day.',
      '3. **Store both.** The original prices and the converted total. Most work, and it needs a migration.',
      '',
      'It suggests the first, with this change:',
      '',
      '```ts',
      'export function orderTotal(lines: OrderLine[], rates: RateTable, currency: Currency = "EUR"): Money {',
      '  const cents = lines.reduce((sum, line) => sum + toCents(convert(line.price, line.currency, currency, rates)) * line.quantity, 0);',
      '  return { currency, cents };',
      '}',
      '```',
      '',
      '> Rounding happens once, on the total, never per line.',
      '',
      'Say which one and I will pass it on.',
    ].join('\n')],
    [t + 9 * MIN, 'user', 'go with 1'],
    [t + 9 * MIN + 6_000, 'chief', 'Passed on to shop-api as a new job, **Totals in one currency**, on branch `hersir/currency-totals`.'],
    [t + 31 * MIN, 'user', 'Put yourself on Opus for the rest of the day'],
    [t + 31 * MIN + 4_000, 'note', 'Chief now on Claude · Opus 5.5'],
    [t + 31 * MIN + 9_000, 'chief', 'Done. The coordinators stay on what they were on.'],
    [t + 62 * MIN, 'user', '@shop-web add dark mode to the shop. Follow the system setting, with a switch in the header.'],
    [t + 62 * MIN + 8_000, 'chief', "Passed on to shop-web as a new job, **Add dark mode**, on branch `hersir/dark-mode`. I'll tell you when it's tested."],
    [t + 96 * MIN, 'user', 'how far is everything?'],
    [t + 96 * MIN + 11_000, 'chief', [
      '- **shop-web** is working on *Add dark mode* with three sub-agents: tokens, the header switch and the product pages.',
      '- **shop-api** finished a first version and is waiting on an answer from you, see below.',
      '- **website** has nothing open.',
    ].join('\n')],
    [now - 38 * MIN, 'chief', [
      'shop-api asks: which currency should totals be in, and how many decimals?',
      '',
      'It found `EUR` in the config and `USD` in two tests, so it did not want to guess.',
    ].join('\n')],
    [now - 4 * MIN, 'chief', 'shop-web’s tester is on its second round. The first one found the header switch missing on the checkout page:\n\n```diff\n- <Header />\n+ <Header themeSwitch />\n```'],
  ];
  return rows.map(([at, speaker, text, attachments], i) => ({
    id: i + 1, at, speaker, text, attachments: attachments ?? [], streaming: false,
  }));
}

function projectsDefault(now) {
  return [
    {
      id: 1, name: 'shop-web', folder: '/home/me/Herd/shop-web', repo: 'git@github.com:acme/shop-web.git',
      provider: 'claude', model: null, effort: null, status: 'working',
      job: { id: 12, title: 'Add dark mode', status: 'working', branch: 'hersir/dark-mode', commit: null, round: 1, since: now - 4 * MIN - 20_000, question: null, pr: null },
      progress: { text: 'Bash: npm test', sub_agents: 3, since: now - 4 * MIN - 20_000 },
      switches: { ...SWITCHES }, warnings: [],
    },
    {
      id: 2, name: 'shop-api', folder: '/home/me/Herd/shop-api', repo: 'git@github.com:acme/shop-api.git',
      provider: 'claude', model: 'sonnet', effort: null, status: 'asks',
      job: { id: 9, title: 'Totals in one currency', status: 'question', branch: 'hersir/currency-totals', commit: null, round: 0, since: now - 38 * MIN,
             question: 'Which currency should totals be in, and how many decimals?', pr: null },
      progress: null,
      switches: { ...SWITCHES, pentest: true }, warnings: [],
    },
    {
      id: 3, name: 'website', folder: '/home/me/Herd/website', repo: 'git@github.com:acme/website.git',
      provider: 'claude', model: null, effort: null, status: 'idle',
      job: null, progress: null, switches: { ...SWITCHES }, warnings: [],
    },
  ];
}

// Lines as the real program gives them: marks of its own, tools (sometimes long, sometimes a
// sub-agent's or the tester's), and whole paragraphs of the coordinator's own words, with Markdown.
function activityFor(now) {
  const lines = [
    '— the coordinator starts —',
    'Bash: git status --short && git branch --show-current && git log --oneline -5 && git fetch origin --prune && git switch -c hersir/dark-mode origin/main',
    'Read: /home/me/Herd/shop-web/src/theme/tokens.css',
    "I'll split this in three: the colour tokens, the switch in the header, and the product pages.\n\nThe tokens come first, because the other two depend on them. **Plan:**\n\n1. Move the 14 hard-coded colours in `tokens.css` to variables, with a dark set under `prefers-color-scheme`.\n2. Add the switch to `Header.tsx` and remember the choice in `localStorage`.\n3. Walk the product pages for anything that still paints its own colours.",
    'sub-agent · Read: /home/me/Herd/shop-web/src/components/Header.tsx',
    'sub-agent · Edit: /home/me/Herd/shop-web/src/theme/tokens.css',
    'sub-agent · Grep: "#[0-9a-fA-F]{3,6}" in src/pages',
    'Edit: src/components/Header.tsx',
    'Bash: npm run lint -- --max-warnings=0 && npx tsc --noEmit && npm test -- --run src/theme src/components/Header.test.tsx',
    'The tokens and the switch are in. One thing I did not expect: `Checkout.tsx` renders its own header, so the switch is missing there.',
    'Bash: git add -A && git commit -m "Add dark mode tokens and header switch"',
    '— the tester starts, round 1 —',
    'tester · Bash: npm ci && npm test -- --run',
    'tester · Read: /home/me/Herd/shop-web/src/pages/Checkout.tsx',
    '— the tester found 1 thing —',
    'Edit: src/pages/Checkout.tsx',
    'Bash: npm test',
  ];
  return lines.map((text, i) => ({ at: now - (lines.length - i) * 17_000, text }));
}

const USAGE = [
  ['General', 'chief', 14, 6, 310_000, 18_000, 2_400_000, 0.84, true],
  ['shop-web', 'chief', 3, 1, 41_000, 2_600, 380_000, 0.11, true],
  ['shop-web', 'coordinator', 4, 31, 1_200_000, 84_000, 9_800_000, 4.12, true],
  ['shop-web', 'sub-agents', 7, 22, 760_000, 51_000, 4_100_000, 2.37, true],
  ['shop-web', 'tester', 2, 6, 180_000, 9_000, 900_000, 0.52, true],
  ['shop-api', 'chief', 2, 1, 28_000, 1_900, 240_000, 0.07, true],
  ['shop-api', 'coordinator', 3, 17, 640_000, 38_000, 5_200_000, null, true],
  ['shop-api', 'pentester', 1, 4, 0, 0, 0, null, false],
  ['website', 'coordinator', 1, 9, 410_000, 21_000, 2_900_000, 1.08, true],
  ['website', 'tester', 1, 3, 96_000, 4_000, 610_000, 0.22, true],
];

const ANSWER = [
  'Passed on to {project} as a new job, **{title}**, on branch `{branch}`.',
  '',
  'What its coordinator will do:',
  '',
  '1. Start from an up-to-date default branch.',
  '2. Build it, with sub-agents where that helps.',
  '3. Hand the finished commit to the tester.',
  '',
  'You can follow it in the line above the text box. To see for yourself afterwards:',
  '',
  '```bash',
  'git fetch && git switch {branch}',
  'npm install && npm run dev',
  '```',
  '',
  "I'll tell you when it's tested.",
].join('\n');

const PROGRESS = [
  ['Read: package.json', 0], ['Read: src/App.tsx', 0], ['Grep: "theme"', 1], ['Edit: src/styles/tokens.css', 2],
  ['Edit: src/components/Header.tsx', 3], ['Bash: npm run lint', 3], ['Edit: src/pages/Home.tsx', 2],
  ['Bash: npm test', 2], ['Bash: git commit', 1], ['Bash: git push', 0],
];

function stress(now, base) {
  const long = 'customer-portal-mobile-redesign-2027-experiment';
  base.projects.push(
    { id: 4, name: long, folder: `/home/me/Herd/${long}`, repo: `git@github.com:acme/${long}.git`, provider: 'codex', model: 'gpt-5.5-codex', effort: 'high', status: 'checking',
      job: { id: 21, title: 'Move the account pages to the new layout', status: 'checking', branch: 'hersir/account-pages-new-layout', commit: '9d1e77a', round: 2, since: now - 71 * MIN, question: null, pr: null },
      progress: { text: 'Tester: npx playwright test --project=chromium --grep "account settings keep their values after a reload"', sub_agents: 0, since: now - 71 * MIN },
      switches: { ...SWITCHES }, warnings: ['Unknown key in hersir.md: "testng"'] },
    { id: 5, name: 'billing', folder: '/home/me/Herd/billing', repo: 'git@github.com:acme/billing.git', provider: 'grok', model: null, effort: null, status: 'waiting',
      job: { id: 17, title: 'Invoices as PDF', status: 'waiting_user', branch: 'hersir/invoice-pdf', commit: 'a81b0c2', round: 3, since: now - 3 * HOUR, question: null, pr: null }, progress: null, switches: { ...SWITCHES }, warnings: [] },
    { id: 6, name: 'docs', folder: '/home/me/Herd/docs', repo: 'git@github.com:acme/docs.git', provider: 'opencode', model: null, effort: null, status: 'review',
      job: { id: 19, title: 'Rewrite the install page', status: 'in_review', branch: 'hersir/install-page', commit: '77c0d3e', round: 1, since: now - 2 * HOUR, question: null, pr: 'https://github.com/acme/docs/pull/112' }, progress: null, switches: { ...SWITCHES }, warnings: [] },
    { id: 7, name: 'infra', folder: '/home/me/Herd/infra', repo: '', provider: 'claude', model: 'haiku', effort: null, status: 'working',
      job: { id: 22, title: 'Nightly backups of the staging database', status: 'delivering', branch: 'hersir/staging-backups', commit: 'c04d2aa', round: 1, since: now - 40_000, question: null, pr: null },
      progress: { text: 'Bash: git push -u origin hersir/staging-backups', sub_agents: 0, since: now - 40_000 }, switches: { ...SWITCHES }, warnings: [] },
    { id: 8, name: 'mobile', folder: '/home/me/Herd/mobile', repo: 'git@github.com:acme/mobile.git', provider: 'claude', model: 'claude-opus-4-8', effort: 'xhigh', status: 'working',
      job: { id: 23, title: 'Offline cart', status: 'queued', branch: null, commit: null, round: 0, since: now - 6 * MIN, question: null, pr: null },
      progress: null, switches: { ...SWITCHES }, warnings: [] },
  );
  base.questions.push({
    id: 4, who: long, tool: 'Bash',
    description: 'docker compose -f docker-compose.yml -f docker-compose.test.yml run --rm --no-deps -e DATABASE_URL=postgres://test:test@db:5432/portal_test web sh -c "npm ci && npx prisma migrate reset --force && npm run test:e2e -- --reporter=line"',
    can_always: false,
  });
  let id = base.messages.length;
  const add = (speaker, text, attachments = []) => base.messages.push({ id: ++id, at: now - 3 * MIN + id * 1000, speaker, text, attachments, streaming: false });
  add('user', `@${long} and @billing: look at https://example.com/a/very/long/address/that/does/not/break/anywhere/on/its/own/because/it/has/no/spaces/at/all?and=a&query=string&that=goes&on=forever and tell me whattheydidwithoutanyspacesinthiswordsoitcannotwrapnormallyandmustbreakanywhere`, [
    { id: 'u1', name: 'totals-sketch.svg', kind: 'image', url: '/api/uploads/u1' },
    { id: 'u2', name: 'a-very-long-file-name-for-the-quarterly-export-of-all-invoices-2027.csv', kind: 'file', url: '/api/uploads/u2' },
  ]);
  add('chief', [
    '# A first-level heading',
    '',
    'Some text with `inline code`, a [link](https://example.com), **bold**, *italic* and ~~struck~~ words, and a long word: ' + 'x'.repeat(140),
    '',
    '## Second level',
    '',
    '### Third level',
    '',
    '- A list item',
    '  - A nested one, with `code`',
    '    1. And a numbered one under it',
    '- [x] A finished task',
    '- [ ] An open task',
    '',
    '| Project | Branch | Commit | Checked by | Result | Notes |',
    '|---|---|---|---|---|---|',
    `| ${long} | hersir/account-pages-new-layout | 9d1e77a | tester, pentester | passed after two rounds | The second round was needed because a form lost its values after a reload |`,
    '| billing | hersir/invoice-pdf | a81b0c2 | tester | failed three times | Waits for you |',
    '',
    '```python',
    'def a_function_with_a_very_long_signature(first_argument: dict[str, list[int]], second_argument: Callable[[int], str], *, keyword_only: bool = False) -> Iterator[tuple[str, int]]:',
    '    """Yield pairs."""',
    '    for key, values in first_argument.items():  # a comment that also runs on for a while, to see how long lines scroll',
    '        yield key, sum(values)',
    '```',
    '',
    '```',
    'a block without a language',
    '```',
    '',
    '---',
    '',
    '> A quote that says something worth keeping apart from the rest.',
  ].join('\n'));
  add('note', `${long}: “Move the account pages to the new layout” failed testing, round 2 of 3`);
  add('note', "The Chief couldn't finish its answer. Claude Code isn't installed, or `claude` isn't on PATH. Install it and sign in with `claude`.");
  return base;
}

function scenario(name, now) {
  if (name === 'empty') {
    return {
      chief: { busy: false, provider: 'claude', model: null, effort: null, waiting: 0 },
      projects: [], questions: [], messages: [], activity: {},
    };
  }
  const base = {
    chief: { busy: false, provider: 'claude', model: 'opus', effort: null, waiting: 0 },
    projects: projectsDefault(now),
    questions: [{ id: 3, who: 'shop-web', tool: 'Bash', description: 'rm -rf build && npm run build', can_always: true }],
    messages: historyDefault(now),
    activity: { 1: activityFor(now) },
  };
  if (name === 'long') {
    // 600 older messages in front of the usual history, to page through with `before=`.
    const older = [];
    for (let i = 0; i < 600; i++) {
      const at = now - 30 * 24 * HOUR + i * 9 * MIN;
      older.push(i % 2
        ? { id: i + 1, at, speaker: 'chief', text: `Older answer ${i + 1}. It mentions \`code\`, a **bold** word and enough text to fill a line or two of the reading column, so the page has something to lay out.`, attachments: [], streaming: false }
        : { id: i + 1, at, speaker: 'user', text: `Older request ${i + 1} for @shop-web`, attachments: [], streaming: false });
    }
    base.messages = [...older, ...base.messages.map((m) => ({ ...m, id: m.id + older.length }))];
  }
  return name === 'stress' ? stress(now, base) : base;
}

// ---------------------------------------------------------------- the server

export function startMock(options = {}) {
  const token = options.token ?? process.env.MOCK_TOKEN ?? 'dev-token';
  const codes = new Set();
  const speed = Number(options.speed ?? process.env.MOCK_SPEED ?? 28);
  const think = Number(options.think ?? process.env.MOCK_THINK ?? 1400);
  const quiet = options.quiet ?? false;

  let db;
  let archive = []; // cleared messages stay searchable
  let nextMessage = 1;
  let nextProject = 100;
  let nextUpload = 10;
  let timers = new Set();
  let turn = null; // the Chief's running turn
  const queue = [];
  const uploads = new Map();
  const streams = new Set();

  function reset(name = options.scenario ?? process.env.MOCK_SCENARIO ?? 'default') {
    for (const t of timers) clearTimeout(t);
    timers = new Set();
    turn = null;
    queue.length = 0;
    archive = [];
    db = scenario(name, Date.now());
    db.providers = providers();
    db.settings = { check_every: 15, working_at_once: 3, projects_in: ['/home/me/Herd'] };
    nextMessage = db.messages.length + 1;
    uploads.clear();
    uploads.set('u1', { name: 'totals-sketch.svg', type: 'image/svg+xml', data: Buffer.from(SKETCH_SVG) });
    uploads.set('u2', { name: 'export.csv', type: 'text/csv', data: Buffer.from('invoice,total\n1,10.00\n') });
  }
  reset();

  const later = (ms, fn) => {
    const t = setTimeout(() => { timers.delete(t); fn(); }, ms);
    timers.add(t);
    return t;
  };

  function emit(event) {
    const line = `data: ${JSON.stringify(event)}\n\n`;
    for (const res of streams) res.write(line);
  }
  const changed = () => emit({ type: 'state' });

  function say(speaker, text, extra = {}) {
    const message = { id: nextMessage++, at: Date.now(), speaker, text, attachments: [], streaming: false, ...extra };
    db.messages.push(message);
    emit({ type: 'message', message });
    return message;
  }

  function stateBody() {
    return { chief: db.chief, providers: db.providers, projects: db.projects, questions: db.questions, settings: db.settings };
  }

  function named(text) {
    const lower = text.toLowerCase();
    return [...db.projects].sort((a, b) => b.name.length - a.name.length).find((p) => lower.includes('@' + p.name.toLowerCase()));
  }

  // One scripted turn of the Chief: think, stream an answer, then put a project to work.
  function startTurn(userMessage) {
    const project = named(userMessage.text) ?? db.projects.find((p) => p.status === 'idle') ?? null;
    const title = userMessage.text.replace(/@\S+\s*/g, '').trim().replace(/[.!?]+$/, '').slice(0, 48) || 'A new job';
    const slug = title.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '');
    const branch = 'hersir/' + ((slug.length > 28 ? slug.slice(0, 29).replace(/-[^-]*$/, '') : slug) || 'job');
    const text = project
      ? ANSWER.replaceAll('{project}', project.name).replaceAll('{title}', title[0].toUpperCase() + title.slice(1)).replaceAll('{branch}', branch)
      : 'There is no project yet. Add one with **Add project** in the side strip, or tell me a folder: `add ~/Herd/shop-web`.';
    db.chief.busy = true;
    changed();
    const mine = { message: null, at: 0, text };
    turn = mine;
    later(think, () => {
      if (turn !== mine) return; // stopped while thinking
      mine.message = say('chief', '', { streaming: true });
      step();
    });

    function step() {
      if (turn !== mine) return;
      if (mine.at >= mine.text.length) return finish();
      const size = 2 + Math.floor(Math.random() * 9);
      const add = mine.text.slice(mine.at, mine.at + size);
      mine.at += size;
      mine.message.text += add;
      emit({ type: 'delta', id: mine.message.id, add });
      later(speed, step);
    }

    function finish() {
      endTurn();
      if (project && project.status !== 'working' && project.status !== 'checking') work(project, title, branch);
    }
  }

  function endTurn() {
    if (!turn) return;
    const { message } = turn;
    turn = null;
    if (message) {
      message.streaming = false;
      emit({ type: 'message', message });
    }
    db.chief.busy = false;
    const next = queue.shift();
    db.chief.waiting = queue.length;
    changed();
    if (next) startTurn(next);
  }

  // A coordinator "works": its progress changes for a while, a tester checks, then it waits to be merged.
  function work(project, title, branch) {
    const since = Date.now();
    project.status = 'working';
    project.job = { id: 30 + project.id, title: title[0].toUpperCase() + title.slice(1), status: 'working', branch, commit: null, round: 0, since, question: null, pr: null };
    project.progress = { text: 'Starting', sub_agents: 0, since };
    db.activity[project.id] = [{ at: since, text: '— the coordinator starts —' }];
    changed();
    let i = 0;
    const tick = () => {
      if (project.status !== 'working') return;
      if (i >= PROGRESS.length) {
        project.status = 'checking';
        project.job.status = 'checking';
        project.job.commit = '3b9e1f4';
        project.progress = { text: 'Tester: npm test', sub_agents: 0, since: Date.now() };
        db.activity[project.id].push({ at: Date.now(), text: '— the tester starts, round 1 —' });
        changed();
        later(6000, () => {
          if (project.status !== 'checking') return;
          project.status = 'review';
          project.job.status = 'in_review';
          project.job.pr = `https://github.com/acme/${project.name}/pull/57`;
          project.progress = null;
          changed();
          say('chief', `${project.name} is done, on branch \`${branch}\`. Commit \`3b9e1f4\` passed testing. Pentest is off.`);
        });
        return;
      }
      const [text, agents] = PROGRESS[i++];
      project.progress = { text, sub_agents: agents, since };
      db.activity[project.id].push({ at: Date.now(), text });
      changed();
      later(1600, tick);
    };
    later(900, tick);
  }

  // -------------------------------------------------------------- requests

  function send(res, status, body) {
    const data = JSON.stringify(body);
    res.writeHead(status, { 'Content-Type': 'application/json', 'Cache-Control': 'no-store' });
    res.end(data);
  }
  const fail = (res, status, error) => send(res, status, { error });

  function readBody(req, limit = 30 * 1024 * 1024) {
    return new Promise((resolve, reject) => {
      const chunks = [];
      let size = 0;
      req.on('data', (c) => {
        size += c.length;
        if (size > limit) { reject(new Error('too large')); req.destroy(); return; }
        chunks.push(c);
      });
      req.on('end', () => resolve(Buffer.concat(chunks)));
      req.on('error', reject);
    });
  }

  async function readJson(req) {
    const raw = await readBody(req);
    if (!raw.length) return {};
    try { return JSON.parse(raw.toString('utf8')); } catch { return null; }
  }

  function parseUpload(contentType, body) {
    const m = /boundary=(?:"([^"]+)"|([^;]+))/i.exec(contentType ?? '');
    if (!m) return null;
    const boundary = Buffer.from('--' + (m[1] ?? m[2]));
    let at = body.indexOf(boundary);
    while (at !== -1) {
      const next = body.indexOf(boundary, at + boundary.length);
      if (next === -1) break;
      const part = body.subarray(at + boundary.length + 2, next - 2); // drop the line ends around the part
      const split = part.indexOf('\r\n\r\n');
      if (split !== -1) {
        const head = part.subarray(0, split).toString('utf8');
        if (/name="file"/i.test(head)) {
          const name = /filename="([^"]*)"/i.exec(head)?.[1] || 'file';
          const type = /content-type:\s*([^\r\n]+)/i.exec(head)?.[1]?.trim() || 'application/octet-stream';
          return { name, type, data: Buffer.from(part.subarray(split + 4)) };
        }
      }
      at = next;
    }
    return null;
  }

  function serveStatic(req, res, pathname) {
    let file = path.normalize(path.join(DIST, decodeURIComponent(pathname)));
    if (!file.startsWith(DIST)) file = path.join(DIST, 'index.html');
    if (pathname === '/' || !fs.existsSync(file) || fs.statSync(file).isDirectory()) file = path.join(DIST, 'index.html');
    if (!fs.existsSync(file)) {
      res.writeHead(404, { 'Content-Type': 'text/plain; charset=utf-8' });
      res.end('The page is not built yet. Run `npm run build` in ui/, or use `npm run dev`.');
      return;
    }
    const type = MIME[path.extname(file)] ?? 'application/octet-stream';
    const cache = file.includes(`${path.sep}assets${path.sep}`) ? 'public, max-age=31536000, immutable' : 'no-cache';
    const headers = { 'Content-Type': type, 'Cache-Control': cache };
    if (file.endsWith('index.html')) headers['Content-Security-Policy'] = CSP; // as the real program sets it
    res.writeHead(200, headers);
    fs.createReadStream(file).pipe(res);
  }

  async function handle(req, res) {
    const url = new URL(req.url, 'http://mock');
    const p = url.pathname;
    const method = req.method ?? 'GET';

    if (!p.startsWith('/api/') && !p.startsWith('/__mock/')) {
      if (method !== 'GET' && method !== 'HEAD') return fail(res, 405, 'Only GET here.');
      return serveStatic(req, res, p);
    }

    // An Origin that is not the program's own address is refused.
    const origin = req.headers.origin;
    if (origin) {
      let host = null;
      try { host = new URL(origin).host; } catch { /* not an address */ }
      if (host !== req.headers.host) return fail(res, 403, 'This address may not call the program.');
    }

    // The one-time code from `hersir-slim open` is traded for the key; this one call needs no key.
    if (p === '/api/enter' && method === 'POST') {
      const body = await readJson(req);
      if (!codes.delete(String(body?.code ?? ''))) return fail(res, 401, 'That link was already used or is too old. Run `hersir-slim open` again.');
      return send(res, 200, { token });
    }

    const bearer = /^Bearer\s+(.+)$/i.exec(req.headers.authorization ?? '')?.[1];
    // A file's address is its own key: its id can't be guessed.
    const isUploadGet = method === 'GET' && p.startsWith('/api/uploads/');
    if (!isUploadGet && bearer !== token) return fail(res, 401, 'The key is missing or wrong. Open Hersir Slim with `hersir-slim open`.');

    if (p === '/__mock/reset' && method === 'POST') {
      const body = await readJson(req);
      reset(body?.scenario ?? 'default');
      changed();
      return send(res, 200, { ok: true });
    }

    if (p === '/api/state' && method === 'GET') return send(res, 200, stateBody());

    if (p === '/api/events' && method === 'GET') {
      res.writeHead(200, { 'Content-Type': 'text/event-stream', 'Cache-Control': 'no-store', Connection: 'keep-alive', 'X-Accel-Buffering': 'no' });
      res.write(`data: ${JSON.stringify({ type: 'ping' })}\n\n`);
      streams.add(res);
      req.on('close', () => streams.delete(res));
      return;
    }

    if (p === '/api/messages' && method === 'GET') {
      const before = Number(url.searchParams.get('before')) || Infinity;
      const limit = Math.min(Math.max(Number(url.searchParams.get('limit')) || 50, 1), 200);
      const q = (url.searchParams.get('q') ?? '').toLowerCase();
      let list = q ? [...archive, ...db.messages].filter((m) => m.text.toLowerCase().includes(q)) : db.messages;
      list = list.filter((m) => m.id < before);
      const page = list.slice(-limit);
      return send(res, 200, { messages: page, more: list.length > page.length });
    }

    if (p === '/api/messages' && method === 'POST') {
      const body = await readJson(req);
      const text = typeof body?.text === 'string' ? body.text : '';
      const ids = Array.isArray(body?.attachments) ? body.attachments : [];
      if (!text.trim() && !ids.length) return fail(res, 400, 'A message needs text or an attachment.');
      const attachments = [];
      for (const id of ids) {
        const u = uploads.get(id);
        if (!u) return fail(res, 400, `There is no upload ${id}.`);
        attachments.push({ id, name: u.name, kind: u.type.startsWith('image/') ? 'image' : 'file', url: `/api/uploads/${id}` });
      }
      const message = say('user', text, { attachments });
      send(res, 200, { message });
      if (turn) {
        queue.push(message);
        db.chief.waiting = queue.length;
        changed();
      } else {
        startTurn(message);
      }
      return;
    }

    if (p === '/api/upload' && method === 'POST') {
      let body;
      try { body = await readBody(req); } catch { return fail(res, 413, 'That file is too large.'); }
      const file = parseUpload(req.headers['content-type'], body);
      if (!file) return fail(res, 400, 'Send the file as multipart, in a field named "file".');
      const id = 'u' + nextUpload++;
      uploads.set(id, file);
      return send(res, 200, { id, name: file.name, kind: file.type.startsWith('image/') ? 'image' : 'file', url: `/api/uploads/${id}` });
    }

    if (isUploadGet) {
      const u = uploads.get(p.slice('/api/uploads/'.length));
      if (!u) return fail(res, 404, 'There is no such upload.');
      res.writeHead(200, { 'Content-Type': u.type, 'Content-Length': u.data.length, 'Cache-Control': 'private, max-age=3600', 'X-Content-Type-Options': 'nosniff' });
      return res.end(u.data);
    }

    if (p === '/api/chat/clear' && method === 'POST') {
      archive.push(...db.messages);
      db.messages = [];
      changed();
      return send(res, 200, { ok: true });
    }

    if (p === '/api/chief/warm' && method === 'POST') {
      return send(res, 200, { ok: true });
    }

    if (p === '/api/chief/stop' && method === 'POST') {
      queue.length = 0;
      endTurn();
      return send(res, 200, { ok: true });
    }

    if (p === '/api/chief/pick' && method === 'POST') {
      const body = await readJson(req);
      const provider = db.providers.find((x) => x.id === body?.provider);
      if (!provider) return fail(res, 400, 'There is no such provider.');
      if (!provider.usable) return fail(res, 400, `${provider.name} cannot be used: ${provider.note ?? 'not usable'}.`);
      const model = body.model == null ? null : provider.models.find((m) => m.value === body.model);
      if (body.model != null && !model) return fail(res, 400, `${provider.name} has no model "${body.model}".`);
      const effort = body.effort ?? null;
      if (effort != null && !(model?.efforts ?? []).includes(effort)) return fail(res, 400, 'That model has no such effort.');
      const was = `${db.chief.provider}/${db.chief.model}`;
      db.chief = { ...db.chief, provider: provider.id, model: model?.value ?? null, effort };
      if (was !== `${provider.id}/${model?.value ?? null}`) say('note', `Chief now on ${provider.name} · ${model?.name ?? 'default'}`);
      changed();
      return send(res, 200, { ok: true });
    }

    if (p === '/api/projects' && method === 'POST') {
      const body = await readJson(req);
      const folder = typeof body?.folder === 'string' ? body.folder.trim().replace(/\/+$/, '') : '';
      if (!folder) return fail(res, 400, 'Give the folder for the project.');
      if (db.projects.some((x) => x.folder === folder)) return fail(res, 409, 'That folder is already a project.');
      if (!body.repo && !body.create && !folder.includes('/')) return fail(res, 400, `There is no Git checkout in ${folder}. Give the repository to clone it there.`);
      const name = folder.split('/').pop();
      const project = {
        id: nextProject++, name, folder, repo: body.repo ?? '', provider: db.chief.provider, model: db.chief.model, effort: db.chief.effort,
        status: 'idle', job: null, progress: null, switches: { ...SWITCHES }, warnings: [],
      };
      db.projects.push(project);
      say('note', body.create ? `${name} started from zero` : `${name} added`);
      changed();
      return send(res, 200, { project });
    }

    const projectCall = /^\/api\/projects\/(\d+)\/(stop|activity)$/.exec(p);
    if (projectCall) {
      const project = db.projects.find((x) => x.id === Number(projectCall[1]));
      if (!project) return fail(res, 404, 'There is no such project.');
      if (projectCall[2] === 'activity' && method === 'GET') {
        return send(res, 200, { lines: (db.activity[project.id] ?? []).slice(-40) });
      }
      if (projectCall[2] === 'stop' && method === 'POST') {
        if (project.status === 'working' || project.status === 'checking') {
          project.status = 'waiting';
          if (project.job) project.job.status = 'waiting_user';
          project.progress = null;
          (db.activity[project.id] ??= []).push({ at: Date.now(), text: 'Stopped by you' });
          changed();
        }
        return send(res, 200, { ok: true });
      }
    }

    const questionCall = /^\/api\/questions\/(\d+)$/.exec(p);
    if (questionCall && method === 'POST') {
      const id = Number(questionCall[1]);
      const body = await readJson(req);
      if (typeof body?.allow !== 'boolean') return fail(res, 400, 'Say whether to allow it.');
      if (!db.questions.some((q) => q.id === id)) return fail(res, 404, 'That question is already answered.');
      db.questions = db.questions.filter((q) => q.id !== id);
      changed();
      return send(res, 200, { ok: true });
    }

    if (p === '/api/usage' && method === 'GET') {
      const from = Number(url.searchParams.get('from')) || 0;
      const to = Number(url.searchParams.get('to')) || Date.now();
      const days = (to - from) / (24 * HOUR);
      const factor = from === 0 ? 19 : days <= 1 ? 1 : days <= 7 ? 4.3 : 11;
      const known = new Set(['General', ...db.projects.map((x) => x.name)]);
      const rows = USAGE.filter((r) => known.has(r[0])).map(([project, role, runs, minutes, input, output, cached, cost, measured]) => ({
        project, role,
        runs: Math.round(runs * factor), minutes: role === 'sub-agents' ? null : Math.round(minutes * factor),
        input: Math.round((input + cached) * factor), output: Math.round(output * factor), cached: Math.round(cached * factor),
        cost: cost == null ? null : Math.round(cost * factor * 100) / 100, measured,
      }));
      const totals = rows.reduce((t, r) => ({
        runs: t.runs + (r.role === 'sub-agents' ? 0 : r.runs), minutes: t.minutes + (r.minutes ?? 0), input: t.input + r.input, output: t.output + r.output,
        cached: t.cached + r.cached, cost: Math.round((t.cost + (r.cost ?? 0)) * 100) / 100,
      }), { runs: 0, minutes: 0, input: 0, output: 0, cached: 0, cost: 0 });
      return send(res, 200, { rows, totals });
    }

    if (p.startsWith('/api/tool/') && method === 'POST') return fail(res, 501, 'The mock has no Chief tools.');

    // As the real program: it answers, then it is gone.
    if (p === '/api/quit' && method === 'POST') {
      res.once('finish', () => void close());
      return send(res, 200, {});
    }

    return fail(res, 404, 'There is no such call.');
  }

  const server = http.createServer((req, res) => {
    handle(req, res).catch((error) => {
      if (!quiet) console.error(error);
      if (!res.headersSent) fail(res, 500, 'The mock broke: ' + error.message);
      else res.end();
    });
  });

  const ping = setInterval(() => emit({ type: 'ping' }), 20_000);
  ping.unref();

  function close() {
    clearInterval(ping);
    for (const t of timers) clearTimeout(t);
    for (const res of streams) res.end();
    server.closeAllConnections?.();
    return new Promise((done) => server.close(() => done()));
  }

  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(options.port ?? Number(process.env.PORT ?? 8787), '127.0.0.1', () => {
      const { port } = server.address();
      resolve({
        port,
        token,
        /** A fresh one-time code, as `hersir-slim open` puts in the address. */
        code: () => {
          const code = 'code-' + Math.random().toString(36).slice(2);
          codes.add(code);
          return code;
        },
        reset,
        /** Cuts every open event stream, as when the program restarts. */
        drop() {
          for (const res of streams) res.destroy();
          streams.clear();
        },
        /** Makes something happen as the program would by itself. */
        say,
        close,
      });
    });
  });
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const mock = await startMock();
  console.log(`Hersir Slim mock on http://127.0.0.1:${mock.port}`);
  console.log(`  with "npm run dev":  http://localhost:5173/#t=${mock.token}`);
  console.log(`  the built page:      http://127.0.0.1:${mock.port}/#t=${mock.token}`);
}
