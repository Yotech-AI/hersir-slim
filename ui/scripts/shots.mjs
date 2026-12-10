// Screenshots of the built page against the mock, to look at: `npm run shots`.
// Everything runs headless; nothing opens on screen. They land in ui/shots/ (not in Git).
//
//   node scripts/shots.mjs                    every scene, light and dark, both sizes
//   node scripts/shots.mjs picker usage       only these scenes
//   node scripts/shots.mjs dark 1440 chat     only this theme, width and scene

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { startMock } from '../mock/server.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const OUT = path.join(HERE, '..', 'shots');
const SIZES = [
  [1440, 900],
  [1000, 700],
];
const THEMES = ['light', 'dark'];

if (!fs.existsSync(path.join(HERE, '..', 'dist', 'index.html'))) {
  console.error('There is no build in dist/. Run `npm run build` first (or `npm run shots`, which does).');
  process.exit(1);
}

const mock = await startMock({ port: 0, quiet: true, speed: 16, think: 1200 });
const base = `http://127.0.0.1:${mock.port}`;

/** Opens the page on a fresh copy of the canned data. */
async function open(page, scenario = 'default') {
  mock.reset(scenario);
  await page.goto(`${base}/#t=${mock.token}`);
  await page.waitForSelector('.composer textarea');
  if (scenario !== 'empty') await page.waitForSelector('.msg');
  else await page.waitForSelector('.welcome');
  await page.waitForTimeout(350); // the code colours arrive
}

const answer = (page, name) => page.getByRole('button', { name, exact: true }).first().click();

const scenes = {
  // The chat with history, and one line of work in progress.
  async chat(page) {
    await open(page);
    await answer(page, 'Allow');
    await page.waitForSelector('.question', { state: 'detached' });
  },

  async question(page) {
    await open(page);
    await page.waitForSelector('.question');
  },

  async streaming(page) {
    await open(page);
    await answer(page, 'Deny');
    await page.locator('.composer textarea').fill('@website add a pricing table to the home page');
    await page.keyboard.press('Enter');
    await page.waitForFunction(() => (document.querySelector('.msg.chief.streaming .md')?.textContent?.length ?? 0) > 330);
  },

  // Before the first word: the real CLI takes some seconds to start.
  async thinking(page) {
    await open(page);
    await answer(page, 'Deny');
    await page.locator('.composer textarea').fill('@website add a pricing table to the home page');
    await page.keyboard.press('Enter');
    await page.waitForSelector('.thinking[role=status]');
  },

  async mention(page) {
    await open(page);
    await answer(page, 'Deny');
    await page.locator('.composer textarea').pressSequentially('Tell @');
    await page.waitForSelector('.mention-pop');
    await page.keyboard.press('ArrowDown');
  },

  async picker(page) {
    await open(page);
    await answer(page, 'Deny');
    await page.locator('.pill').click();
    await page.waitForSelector('.picker-pop .efforts');
  },

  async 'picker-more'(page) {
    await open(page);
    await answer(page, 'Deny');
    await page.locator('.pill').click();
    await page.getByRole('button', { name: /More models/ }).click();
    await page.waitForFunction(() => document.querySelectorAll('.picker-pop .model').length > 8);
    await page.keyboard.press('ArrowDown');
  },

  async work(page) {
    await open(page);
    await answer(page, 'Deny');
    await page.locator('.work-line').first().click();
    await page.waitForSelector('.work-log li time');
    // One of the coordinator's own paragraphs, opened in full.
    await page.locator('.work-log li.words .work-entry').last().click();
  },

  async usage(page) {
    await open(page);
    await page.getByRole('button', { name: 'Usage' }).click();
    await page.waitForSelector('.usage tfoot');
    await page.getByText('7 days').click();
    await page.waitForTimeout(200);
  },

  async 'add-project'(page) {
    await open(page);
    await page.getByRole('button', { name: 'Add project' }).click();
    await page.locator('.field input').nth(0).fill('git@github.com:acme/newsletter.git');
    await page.locator('.field input').nth(1).fill('/home/me/Herd/newsletter');
  },

  async empty(page) {
    await open(page, 'empty');
  },

  async 'no-token'(page) {
    await page.evaluate(() => localStorage.clear()).catch(() => {});
    await page.goto('about:blank');
    await page.goto(`${base}/`);
    await page.evaluate(() => localStorage.clear());
    await page.reload();
    await page.waitForSelector('.no-key');
  },

  async folded(page) {
    await open(page);
    await answer(page, 'Deny');
    await page.getByRole('button', { name: 'Hide the projects' }).click();
    await page.waitForSelector('.app.folded');
    await page.reload(); // it is remembered
    await page.waitForSelector('.app.folded .msg');
    await page.waitForTimeout(350);
  },

  // Not asked for, but worth a look: older history, files, a failed send, search, the confirm,
  // and long names and long lines everywhere.
  async history(page) {
    await open(page);
    await answer(page, 'Deny');
    await page.locator('.scroller').evaluate((el) => {
      const row = el.querySelector('.attached-image').closest('.msg');
      el.scrollTop = row.offsetTop - 150;
    });
    await page.locator('.msg.user').nth(5).hover();
  },

  async table(page) {
    await open(page);
    await answer(page, 'Deny');
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    await page.mouse.move(700, 300);
    const up = await page.locator('.scroller').evaluate((el) => el.scrollTop - (el.querySelector('table').closest('.msg').offsetTop - 120));
    await page.mouse.wheel(0, -up);
    await page.waitForSelector('.jump');
  },

  async drafts(page) {
    await open(page);
    await answer(page, 'Deny');
    const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64');
    await page.locator('.composer input[type=file]').setInputFiles([
      { name: 'sketch.png', mimeType: 'image/png', buffer: png },
      { name: 'quarterly-export-of-all-invoices-2027-final-version.csv', mimeType: 'text/csv', buffer: Buffer.from('a,b') },
    ]);
    await page.waitForFunction(() => document.querySelectorAll('.draft.done').length === 2);
    await page.locator('.composer textarea').fill('@shop-api the totals in this export are wrong.\nCompare them with the sketch and tell me which rows differ.');
  },

  async failed(page) {
    await open(page);
    await answer(page, 'Deny');
    await page.route('**/api/messages', (route) => (route.request().method() === 'POST' ? route.abort() : route.continue()));
    await page.locator('.composer textarea').fill('@shop-web ship it');
    await page.keyboard.press('Enter');
    await page.waitForSelector('.msg.failed');
  },

  async search(page) {
    await open(page);
    await page.keyboard.press('Control+k');
    await page.locator('.search-field input').fill('currency');
    await page.waitForSelector('.found-row');
    await page.keyboard.press('ArrowDown');
  },

  async clear(page) {
    await open(page);
    await page.getByRole('button', { name: 'Clear chat' }).click();
    await page.waitForSelector('dialog[open]');
  },

  async stress(page) {
    await open(page, 'stress');
  },

  async 'stress-top'(page) {
    await open(page, 'stress');
    await page.locator('.scroller').evaluate((el) => {
      const row = [...el.querySelectorAll('.msg.chief')].at(-1);
      el.scrollTop = row.offsetTop - 60;
    });
    await page.waitForTimeout(150);
  },

  async 'stress-picker'(page) {
    await open(page, 'stress');
    await page.locator('.composer textarea').pressSequentially('@');
    await page.waitForSelector('.mention-pop');
  },
};

const args = process.argv.slice(2);
const wantThemes = THEMES.filter((t) => args.includes(t));
const wantSizes = SIZES.filter(([w]) => args.includes(String(w)));
const wantScenes = Object.keys(scenes).filter((s) => args.includes(s));
const themes = wantThemes.length ? wantThemes : THEMES;
const sizes = wantSizes.length ? wantSizes : SIZES;
const names = wantScenes.length ? wantScenes : Object.keys(scenes);

fs.mkdirSync(OUT, { recursive: true });
const browser = await chromium.launch({ headless: true });
let failed = 0;

try {
  for (const theme of themes) {
    for (const [width, height] of sizes) {
      for (const name of names) {
        // A fresh browser profile per shot: nothing remembered from the one before.
        const context = await browser.newContext({ viewport: { width, height }, colorScheme: theme, deviceScaleFactor: 1 });
        const page = await context.newPage();
        const problems = [];
        page.on('pageerror', (error) => problems.push(String(error)));
        page.on('console', (message) => {
          if (message.type() === 'error' && !/401|ERR_FAILED/.test(message.text())) problems.push(message.text());
        });
        const file = `${name}-${theme}-${width}.png`;
        try {
          await scenes[name](page);
          await page.waitForTimeout(220); // let a popover finish arriving
          await page.screenshot({ path: path.join(OUT, file) });
          console.log(problems.length ? `! ${file}\n    ${problems.join('\n    ')}` : `  ${file}`);
          if (problems.length) failed++;
        } catch (error) {
          failed++;
          console.log(`x ${file}\n    ${String(error).split('\n')[0]}`);
          await page.screenshot({ path: path.join(OUT, file) }).catch(() => {});
        }
        await context.close();
      }
    }
  }
} finally {
  await browser.close();
  await mock.close();
}

console.log(`\nSaved in ${OUT}`);
if (failed) {
  console.log(`${failed} scene(s) had a problem.`);
  process.exitCode = 1;
}
