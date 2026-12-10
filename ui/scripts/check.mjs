// Behaviour checks of the built page against the mock, headless: `npm run check`.
// Each check drives the page as a person would, mostly by keyboard, and says what it found.

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { startMock } from '../mock/server.mjs';

const HERE = path.dirname(fileURLToPath(import.meta.url));
if (!fs.existsSync(path.join(HERE, '..', 'dist', 'index.html'))) {
  console.error('There is no build in dist/. Run `npm run build` first.');
  process.exit(1);
}

const mock = await startMock({ port: 0, quiet: true, speed: 25, think: 600 });
const base = `http://127.0.0.1:${mock.port}`;
const browser = await chromium.launch({ headless: true });

const results = [];
const only = process.argv.slice(2);

function expect(condition, message) {
  if (!condition) throw new Error(message);
}

async function check(name, scenario, run) {
  if (only.length && !only.some((word) => name.includes(word))) return;
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 } });
  await context.grantPermissions(['clipboard-read', 'clipboard-write']).catch(() => {});
  const page = await context.newPage();
  const errors = [];
  page.on('pageerror', (error) => errors.push(String(error)));
  page.on('console', (m) => {
    // Refusals the checks provoke on purpose, and the stream being cut, are not the page's errors.
    if (m.type() === 'error' && !/status of 40\d|ERR_INCOMPLETE_CHUNKED_ENCODING|ERR_CONNECTION|ERR_FAILED/.test(m.text())) errors.push(m.text());
  });
  try {
    if (scenario) {
      mock.reset(scenario);
      await page.goto(`${base}/#t=${mock.token}`);
      await page.waitForSelector(scenario === 'empty' ? '.welcome' : '.msg');
    }
    await run(page, context);
    expect(!errors.length, 'the page logged errors: ' + errors.join(' | '));
    results.push([true, name]);
    console.log(`  ok    ${name}`);
  } catch (error) {
    results.push([false, name]);
    console.log(`  FAIL  ${name}\n        ${String(error.message ?? error).split('\n')[0]}`);
    if (process.env.DEBUG) console.log(error.stack);
  }
  await context.close();
}

const box = (page) => page.locator('.composer textarea');
const atEnd = (page) =>
  page.locator('.scroller').evaluate((el) => el.scrollHeight - el.scrollTop - el.clientHeight < 4);
const idle = (page) => page.waitForSelector('.send:not(.stop)', { timeout: 15000 });

await check('the key is taken from the address and removed from it', 'default', async (page) => {
  expect((await page.evaluate(() => location.hash)) === '', 'the key is still in the address bar');
  expect((await page.evaluate(() => localStorage.getItem('hersir-slim.token'))) === mock.token, 'the key was not remembered');
  await page.reload();
  await page.waitForSelector('.msg');
});

await check('without a key, and with a wrong one, one calm line shows', null, async (page) => {
  await page.goto(`${base}/`);
  await page.waitForSelector('.no-key');
  expect((await page.locator('.no-key').innerText()).includes('hersir-slim open'), 'the line does not say how to open it');
  await page.goto(`${base}/#t=wrong`);
  await page.reload();
  await page.waitForSelector('.no-key');
  // A new address with the right key, in the page that is already open.
  await page.evaluate((t) => { location.hash = 't=' + t; }, mock.token);
  mock.reset('default');
  await page.waitForSelector('.msg');
});

await check('a one-time code in the address opens the page, once', null, async (page) => {
  mock.reset('default');
  await page.goto(`${base}/#c=${mock.code()}`);
  await page.waitForSelector('.msg');
  expect(!page.url().includes('c='), 'the code stayed in the address');
  // The same code again, in a browser that remembers nothing: it is spent.
  const used = page.url();
  await page.evaluate(() => localStorage.clear());
  await page.goto(`${used}#c=spent-code`);
  await page.reload();
  await page.waitForSelector('.no-key');
});

await check('the first paint needs no data', null, async (page) => {
  mock.reset('default');
  await page.route('**/api/**', async (route) => {
    await new Promise((done) => setTimeout(done, 1500));
    await route.continue();
  });
  const started = Date.now();
  await page.goto(`${base}/#t=${mock.token}`);
  await page.waitForSelector('.composer textarea');
  await page.waitForSelector('.strip-head');
  const took = Date.now() - started;
  expect(took < 1200, `the shell took ${took} ms while the program was slow to answer`);
  expect(await box(page).evaluate((el) => el === document.activeElement), 'the text box is not ready to type in');
  expect((await page.locator('.welcome').count()) === 0, 'the welcome flashed before the messages arrived');
});

await check('@ opens the projects; arrows and Enter pick one', 'default', async (page) => {
  await box(page).pressSequentially('ask @sh');
  await page.waitForSelector('.mention-pop');
  expect((await page.locator('.mention-option').count()) === 2, 'the list is not filtered to shop-web and shop-api');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('Enter');
  expect((await box(page).inputValue()) === 'ask @shop-api ', `the text box holds "${await box(page).inputValue()}"`);
  expect((await page.locator('.mention-pop').count()) === 0, 'the list stayed open');
  await box(page).pressSequentially('and @web');
  await page.waitForSelector('.mention-pop');
  await page.keyboard.press('Escape');
  expect((await page.locator('.mention-pop').count()) === 0, 'Esc did not close the list');
  expect((await box(page).inputValue()) === 'ask @shop-api and @web', 'Esc changed the text');
});

await check('Shift+Enter is a new line, Enter sends, the answer streams and ends', 'default', async (page) => {
  const before = await box(page).evaluate((el) => el.offsetHeight);
  await box(page).pressSequentially('@website first line');
  await page.keyboard.press('Shift+Enter');
  await box(page).pressSequentially('second line');
  const grown = await box(page).evaluate((el) => el.offsetHeight);
  expect(grown > before, 'the text box did not grow');
  const count = await page.locator('.msg.user').count();
  await page.keyboard.press('Enter');
  await page.waitForFunction((n) => document.querySelectorAll('.msg.user').length === n + 1, count);
  expect((await box(page).inputValue()) === '', 'the text box was not emptied');
  const sent = page.locator('.msg.user').last();
  expect((await sent.locator('.bubble').innerText()) === '@website first line\nsecond line', 'the message is not shown as written');
  expect((await sent.locator('.at').innerText()) === '@website', '@website is not shown as a chip');
  await page.waitForSelector('.send.stop');
  await page.waitForSelector('.msg.chief.streaming .md-block');
  expect(await atEnd(page), 'the chat is not at the newest message while streaming');
  await idle(page);
  expect((await page.locator('.msg.chief.streaming').count()) === 0, 'a message is still marked as streaming');
  expect((await page.locator('.msg.chief').last().locator('.code').count()) === 1, 'the answer has no code block');
  expect(await atEnd(page), 'the chat is not at the newest message after the answer');
  // The mock then puts website to work: its line shows above the text box.
  await page.waitForFunction(() => [...document.querySelectorAll('.work-name')].some((el) => el.textContent === 'website'));
});

await check('scrolling up while it streams lets go; "Jump to latest" goes back', 'default', async (page) => {
  await box(page).fill('@website again');
  await page.keyboard.press('Enter');
  await page.waitForSelector('.msg.chief.streaming .md-block');
  await page.locator('.scroller').hover();
  await page.mouse.wheel(0, -500);
  await page.waitForSelector('.jump');
  const top = await page.locator('.scroller').evaluate((el) => el.scrollTop);
  await page.waitForTimeout(600); // more text arrives
  const later = await page.locator('.scroller').evaluate((el) => el.scrollTop);
  expect(Math.abs(later - top) < 2, 'the chat moved while the reader was scrolled up');
  await page.locator('.jump').click();
  expect(await atEnd(page), 'Jump to latest did not go to the end');
  expect((await page.locator('.jump').count()) === 0, 'the button stayed');
  await idle(page);
  expect(await atEnd(page), 'the chat did not stay at the end afterwards');
});

await check('Esc stops the Chief while it is busy', 'default', async (page) => {
  await box(page).fill('@website stop me');
  await page.keyboard.press('Enter');
  await page.waitForSelector('.msg.chief.streaming .md-block');
  await page.keyboard.press('Escape');
  await page.waitForSelector('.send:not(.stop)', { timeout: 1500 });
  const text = await page.locator('.msg.chief').last().innerText();
  expect(!text.includes("I'll tell you when it's tested"), 'the answer ran to its end');
});

await check('older messages load at the top, and the reader stays where they were', 'long', async (page) => {
  await page.waitForTimeout(200);
  const loaded = await page.locator('.msg').count();
  expect(loaded === 50, `the first page has ${loaded} messages, not 50`);
  const scroller = page.locator('.scroller');
  // Go near the top in steps, as a wheel would.
  const anchor = await page.evaluate(() => document.querySelectorAll('.msg')[3].id);
  await scroller.evaluate((el) => { el.scrollTop = 500; });
  await page.waitForTimeout(50);
  const before = await page.evaluate((id) => document.getElementById(id).getBoundingClientRect().top, anchor);
  await scroller.evaluate((el) => { el.scrollTop = 380; });
  await page.waitForFunction(() => document.querySelectorAll('.msg').length >= 100);
  const after = await page.evaluate((id) => document.getElementById(id).getBoundingClientRect().top, anchor);
  expect(Math.abs(after - (before + 120)) < 3, `the message under the reader moved by ${Math.round(after - before - 120)} px`);
});

await check('the picker works by keyboard', 'default', async (page) => {
  await box(page).focus();
  await page.keyboard.press('Tab'); // +
  await page.keyboard.press('Tab'); // the pill
  expect(await page.locator('.pill').evaluate((el) => el === document.activeElement), 'Tab did not reach the picker');
  await page.keyboard.press('Enter');
  await page.waitForSelector('.picker-pop');
  const focused = () => page.evaluate(() => document.activeElement?.textContent ?? '');
  const downTo = async (start) => {
    for (let i = 0; i < 30 && !(await focused()).startsWith(start); i++) await page.keyboard.press('ArrowDown');
    expect((await focused()).startsWith(start), `the arrows never reached "${start}"`);
  };
  expect((await focused()).startsWith('Opus 5.5'), `the keyboard starts on "${await focused()}", not on what is picked`);
  // Default plus the four current models; the nine older ones wait behind "More models".
  expect((await page.locator('.picker-pop .model').count()) === 5, `${await page.locator('.picker-pop .model').count()} models show at first, not 5`);
  const levels = await page.locator('.picker-pop .effort').allInnerTexts();
  expect(levels.join(' ') === 'Default Low Medium High X-high Max', `the effort levels read "${levels.join(' ')}"`);
  const oneLine = await page.locator('.efforts-levels').evaluate((el) => new Set([...el.children].map((c) => c.offsetTop)).size === 1 && el.scrollWidth <= el.clientWidth);
  expect(oneLine, 'the effort levels do not fit on one line');
  await downTo('Sonnet 5.5');
  await page.keyboard.press('Enter');
  await page.waitForFunction(() => document.querySelector('.pill-text')?.textContent === 'Claude · Sonnet 5.5');
  expect((await page.locator('.picker-pop').count()) === 0, 'the list stayed open after picking');
  await page.waitForFunction(() => [...document.querySelectorAll('.msg.note')].some((el) => el.textContent.includes('Chief now on Claude · Sonnet 5.5')));
  // An effort level, then Esc.
  await page.locator('.pill').focus();
  await page.keyboard.press('ArrowDown');
  await page.waitForSelector('.picker-pop .efforts');
  await downTo('Low');
  await page.keyboard.press('Enter');
  await page.waitForFunction(() => document.querySelector('.pill-text')?.textContent === 'Claude · Sonnet 5.5 · low');
  await page.keyboard.press('Escape');
  expect((await page.locator('.picker-pop').count()) === 0, 'Esc did not close the picker');
  expect(await page.locator('.pill').evaluate((el) => el === document.activeElement), 'the keyboard did not return to the pill');
  // "More models" opens in place; an older model that is picked is in view the next time.
  await page.keyboard.press('Enter');
  await downTo('More models');
  await page.keyboard.press('Enter');
  expect((await page.locator('.picker-pop .model').count()) === 14, 'the older models did not show');
  await downTo('Opus 4.8');
  await page.keyboard.press('Enter');
  // The effort level is kept, because the new model has it too.
  await page.waitForFunction(() => document.querySelector('.pill-text')?.textContent === 'Claude · Opus 4.8 · low');
  await page.locator('.pill').click();
  await page.waitForSelector('.picker-pop');
  expect((await focused()).startsWith('Opus 4.8'), `reopened, the keyboard is on "${await focused()}"`);
  const inView = await page.evaluate(() => {
    const pop = document.querySelector('.picker-pop').getBoundingClientRect();
    const row = document.activeElement.getBoundingClientRect();
    return pop.height <= innerHeight && pop.top >= 0 && row.top >= pop.top && row.bottom <= pop.bottom;
  });
  expect(inView, 'the picked model is outside the list, or the list is taller than the window');
  // A provider that cannot be used is listed with its note and cannot be picked.
  expect((await page.locator('.prov.off').count()) === 3, 'the unusable providers are not listed');
  expect((await page.locator('.prov.off [data-nav]').count()) === 0, 'an unusable provider can be picked');
});

await check('a quiet "Thinking" holds the place of the answer, and nothing moves when it starts', 'default', async (page) => {
  await box(page).fill('@website think first');
  await page.keyboard.press('Enter');
  await page.waitForSelector('.thinking[role=status]');
  const before = await page.locator('.scroller').evaluate((el) => el.scrollHeight);
  const top = await page.locator('.msg.chief.streaming').evaluate((el) => el.getBoundingClientRect().top);
  await page.waitForSelector('.msg.chief.streaming .md-block');
  const [after, topAfter] = await page.evaluate(() => [
    document.querySelector('.scroller').scrollHeight,
    document.querySelector('.msg.chief.streaming').getBoundingClientRect().top,
  ]);
  expect(after === before, `the chat grew by ${after - before} px when the first words came`);
  expect(Math.abs(topAfter - top) < 1, `the answer started ${Math.round(topAfter - top)} px away from the indicator`);
  await idle(page);
});

await check('the real program\'s shapes: job states, a pull request, an error note, long activity', 'stress', async (page) => {
  const lines = (await page.locator('.work-summary').allInnerTexts()).map((t) => t.replace(/\s+/g, ' '));
  expect(lines.some((t) => t.startsWith('infra · pushing')), `no line says "pushing": ${lines.join(' / ')}`);
  expect(lines.some((t) => t.startsWith('mobile · waiting for a free place')), 'no line says "waiting for a free place"');
  const pr = page.locator('.project-pr');
  expect((await pr.count()) === 1, 'the project in review has no pull request link');
  expect((await pr.getAttribute('href')) === 'https://github.com/acme/docs/pull/112' && (await pr.getAttribute('target')) === '_blank' && (await pr.getAttribute('rel')) === 'noopener noreferrer', 'the pull request link is not a safe link in a new tab');
  expect((await page.locator('.project-row', { hasText: 'docs' }).locator('.project-status').innerText()) === 'in review', 'the strip does not show the project status');
  const note = page.locator('.msg.note').last();
  expect((await note.locator('code').count()) === 2, 'the note does not show its inline code');
  // Activity: one line each, however long; the whole text on a click.
  await page.locator('.work-line').first().click();
  await page.waitForSelector('.work-entry');
  const heights = await page.locator('.work-log li').evaluateAll((items) => items.map((li) => li.offsetHeight));
  expect(Math.max(...heights) < 30, `an activity entry is ${Math.max(...heights)} px high before it is opened`);
  const words = page.locator('.work-log li.words .work-entry').first();
  expect((await words.getAttribute('title')).includes('\n'), 'the title does not hold the whole text');
  await words.click();
  expect((await words.evaluate((el) => el.closest('li').offsetHeight)) > 60, 'a click did not open the entry');
  expect((await page.locator('.work-log li.tool').count()) > 5 && (await page.locator('.work-log li.marker').count()) > 1, 'tool lines and marks are not told apart');
  const wide = await page.evaluate(() => document.documentElement.scrollWidth > innerWidth);
  expect(!wide, 'something is wider than the window');
});

await check('search finds text and goes to a loaded message', 'default', async (page) => {
  await page.keyboard.press('Control+k');
  await page.waitForSelector('.search-field input');
  await page.keyboard.type('footer links');
  await page.waitForSelector('.found-row');
  const rows = await page.locator('.found-row').count();
  expect(rows >= 2, `only ${rows} result(s) for "footer links"`);
  await page.keyboard.press('ArrowDown');
  const id = await page.locator('.found-row[aria-selected="true"]').getAttribute('id');
  await page.keyboard.press('Enter');
  await page.waitForSelector('dialog[open]', { state: 'detached' });
  const target = `#m-${id.replace('found-', '')}`;
  await page.waitForSelector(`${target}.found`);
  const visible = await page.locator(target).evaluate((el) => {
    const r = el.getBoundingClientRect();
    return r.top >= 0 && r.top < innerHeight - 200;
  });
  expect(visible, 'the message found is not in view');
});

await check('dialogs close on Esc and give the keyboard back', 'default', async (page) => {
  const usage = page.getByRole('button', { name: 'Usage' });
  await usage.focus();
  await page.keyboard.press('Enter');
  await page.waitForSelector('.usage tfoot');
  expect((await page.locator('.usage .unmeasured').innerText()) === 'not measured', '"not measured" is missing');
  await page.keyboard.press('ArrowRight'); // the period picker has the keyboard: 7 days
  await page.waitForFunction(() => document.querySelector('.segment input:checked')?.value === '7');
  // Tab stays inside the dialog.
  for (let i = 0; i < 6; i++) {
    await page.keyboard.press('Tab');
    const inside = await page.evaluate(() => !document.activeElement || document.activeElement === document.body || !!document.activeElement.closest('dialog'));
    expect(inside, 'Tab left the dialog');
  }
  await page.keyboard.press('Escape');
  await page.waitForSelector('dialog[open]', { state: 'detached' });
  expect(await usage.evaluate((el) => el === document.activeElement), 'the keyboard did not return to the Usage button');
});

await check('a project is added from the dialog', 'default', async (page) => {
  await page.getByRole('button', { name: 'Add project' }).click();
  await page.waitForSelector('dialog[open] .field input');
  expect(await page.locator('.field input').first().evaluate((el) => el === document.activeElement), 'the first field does not have the keyboard');
  await page.keyboard.type('git@github.com:acme/newsletter.git');
  await page.keyboard.press('Tab');
  await page.keyboard.type('/home/me/Herd/shop-web');
  await page.keyboard.press('Enter');
  await page.waitForSelector('.form-problem');
  expect((await page.locator('.form-problem').innerText()).includes('already a project'), "the program's refusal is not shown");
  await page.locator('.field input').nth(1).fill('/home/me/Herd/newsletter');
  await page.keyboard.press('Tab');
  await page.keyboard.press('Space'); // Start from zero
  expect(await page.locator('.switch').isChecked(), 'the switch did not turn on');
  await page.keyboard.press('Enter');
  await page.waitForSelector('dialog[open]', { state: 'detached' });
  await page.waitForFunction(() => [...document.querySelectorAll('.project-name')].some((el) => el.textContent === 'newsletter'));
  await page.waitForFunction(() => [...document.querySelectorAll('.msg.note')].some((el) => el.textContent.includes('newsletter started from zero')));
});

await check('a question is answered from its card', 'default', async (page) => {
  await page.waitForSelector('.question');
  expect((await page.locator('.question-who').innerText()).replace(/\s+/g, ' ') === 'shop-web asks to use Bash', 'the card does not say who asks for what');
  await page.getByRole('button', { name: 'Always allow' }).click();
  await page.waitForSelector('.question', { state: 'detached' });
  await page.waitForTimeout(300);
  expect((await page.locator('.question').count()) === 0, 'the question came back');
});

await check('work in progress opens, refreshes and stops', 'default', async (page) => {
  const line = page.locator('.work-line');
  expect((await line.locator('.work-summary').innerText()).replace(/\s+/g, ' ') === 'shop-web · working · 3 sub-agents · 4 min', `the line reads "${(await line.locator('.work-summary').innerText()).replace(/\s+/g, ' ')}"`);
  await line.focus();
  await page.keyboard.press('Enter');
  await page.waitForSelector('.work-log li time');
  expect((await page.locator('.work-panel textarea, .work-panel input').count()) === 0, 'there is a way to write to the coordinator');
  await page.getByRole('button', { name: 'Stop', exact: true }).click();
  await page.waitForSelector('.tray', { state: 'detached' });
  await page.waitForFunction(() => document.querySelector('.project-status')?.textContent === 'waiting');
});

await check('a click on a project names it in the text box and opens nothing', 'default', async (page) => {
  await box(page).fill('look at');
  await page.locator('.project', { hasText: 'website' }).click();
  expect((await box(page).inputValue()) === 'look at @website ', `the text box holds "${await box(page).inputValue()}"`);
  expect(await box(page).evaluate((el) => el === document.activeElement), 'the text box does not have the keyboard');
  expect((await page.locator('dialog[open], .pop').count()) === 0, 'something opened');
});

await check('files are attached with +, by pasting and by dropping, and sent', 'default', async (page) => {
  const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64');
  await page.locator('.composer input[type=file]').setInputFiles([
    { name: 'dot.png', mimeType: 'image/png', buffer: png },
    { name: 'notes.txt', mimeType: 'text/plain', buffer: Buffer.from('hello') },
  ]);
  await page.waitForFunction(() => document.querySelectorAll('.draft.done').length === 2);
  // Paste and drop, as the browser reports them.
  for (const type of ['paste', 'drop']) {
    await page.evaluate(async ({ type, bytes }) => {
      const data = new DataTransfer();
      data.items.add(new File([Uint8Array.from(atob(bytes), (c) => c.charCodeAt(0))], `${type}d.png`, { type: 'image/png' }));
      const target = type === 'paste' ? document.querySelector('.composer textarea') : document.body;
      const event = type === 'paste'
        ? new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true })
        : new DragEvent('drop', { dataTransfer: data, bubbles: true, cancelable: true });
      target.dispatchEvent(event);
    }, { type, bytes: png.toString('base64') });
  }
  await page.waitForFunction(() => document.querySelectorAll('.draft.done').length === 4);
  await page.getByRole('button', { name: 'Remove notes.txt' }).click();
  expect((await page.locator('.draft').count()) === 3, 'the file was not removed');
  await box(page).fill('three pictures');
  await page.keyboard.press('Enter');
  await page.waitForFunction(() => document.querySelectorAll('.msg.user:last-of-type .attached-image, .msg.user .attached-image').length >= 3);
  const loaded = await page.locator('.msg.user').last().locator('.attached-image img').first().evaluate(
    (img) => new Promise((done) => (img.complete ? done(img.naturalWidth > 0) : img.addEventListener('load', () => done(true)))),
  );
  expect(loaded, 'the picture in the sent message does not load');
  expect((await page.locator('.draft').count()) === 0, 'the files stayed in the text box');
  await idle(page);
});

await check('the chat stays at its end while the text box grows, and Page Up lets go', 'default', async (page) => {
  const atEnd = () => page.evaluate(() => {
    const el = document.querySelector('.scroller');
    return { toEnd: Math.round(el.scrollHeight - el.scrollTop - el.clientHeight), jump: !!document.querySelector('.jump') };
  });
  const settled = async (what) => {
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    const now = await atEnd();
    expect(now.toEnd <= 1 && !now.jump, `after ${what} the chat is ${now.toEnd} px from its end${now.jump ? ', with "Jump to latest" showing' : ''}`);
  };
  await page.getByRole('button', { name: 'Deny' }).click();
  await page.waitForSelector('.question', { state: 'detached' });
  await settled('the answer');
  const png = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==', 'base64');
  await page.locator('.composer input[type=file]').setInputFiles([
    { name: 'sketch.png', mimeType: 'image/png', buffer: png },
    { name: 'quarterly-export-of-all-invoices-2027-final-version.csv', mimeType: 'text/csv', buffer: Buffer.from('a,b') },
  ]);
  await settled('attaching');
  await page.waitForFunction(() => document.querySelectorAll('.draft.done').length === 2);
  await settled('the uploads');
  await box(page).fill('@shop-api the totals in this export are wrong.\nCompare them with the sketch and tell me which rows differ.');
  await settled('two lines of text');
  await box(page).fill(Array.from({ length: 14 }, (_, i) => `line ${i + 1}`).join('\n'));
  await settled('fourteen lines of text');
  await page.locator('.work-line').first().click();
  await page.waitForSelector('.work-entry');
  await settled('opening the work in progress');
  await box(page).fill('');
  await settled('emptying the text box');
  // Page Up from the text box goes back in the chat and lets go of its end.
  await box(page).focus();
  await page.keyboard.press('PageUp');
  await page.waitForSelector('.jump');
  expect((await atEnd()).toEnd > 100, 'Page Up did not go back');
  await page.keyboard.press('PageDown');
  await page.keyboard.press('PageDown');
  await page.waitForSelector('.jump', { state: 'detached' });
});

await check('code and messages are copied', 'default', async (page) => {
  const code = page.locator('.code').last();
  await code.locator('[data-copy]').click();
  await page.waitForFunction(() => [...document.querySelectorAll('[data-copy]')].some((b) => b.textContent === 'Copied'));
  const copied = await page.evaluate(() => navigator.clipboard.readText());
  expect(copied === '- <Header />\n+ <Header themeSwitch />', `the clipboard holds ${JSON.stringify(copied)}`);
  const message = page.locator('.msg.user').last();
  await message.hover();
  await message.getByRole('button', { name: 'Copy message' }).click();
  expect((await page.evaluate(() => navigator.clipboard.readText())) === 'how far is everything?', 'the message was not copied');
});

await check('Markdown renders: headings, lists, tables, links, code', 'stress', async (page) => {
  const md = page.locator('.msg.chief').last();
  for (const tag of ['h1', 'h2', 'h3', 'ul', 'ol', 'table', 'blockquote', 'hr', 'pre', 'del', 'input[type=checkbox]']) {
    expect((await md.locator(tag).count()) > 0, `no <${tag}> in the answer`);
  }
  const link = md.locator('a').first();
  expect((await link.getAttribute('target')) === '_blank' && (await link.getAttribute('rel')).includes('noopener'), 'a link does not open safely in a new tab');
  expect((await md.locator('.hljs-keyword').count()) > 0, 'the code has no colours');
  // Nothing pushes the page sideways, however long the names and lines.
  const wide = await page.evaluate(() => document.documentElement.scrollWidth > innerWidth || document.querySelector('.scroller').scrollWidth > document.querySelector('.scroller').clientWidth);
  expect(!wide, 'something is wider than the window');
});

await check('the chat is cleared after a confirm', 'default', async (page) => {
  await page.getByRole('button', { name: 'Clear chat' }).click();
  await page.waitForSelector('dialog[open]');
  expect(await page.getByRole('button', { name: 'Cancel' }).evaluate((el) => el === document.activeElement), 'Cancel is not the safe default');
  await page.keyboard.press('Enter'); // Cancel
  await page.waitForSelector('dialog[open]', { state: 'detached' });
  expect((await page.locator('.msg').count()) > 0, 'Cancel cleared the chat');
  await page.getByRole('button', { name: 'Clear chat' }).click();
  await page.locator('dialog[open]').getByRole('button', { name: 'Clear chat' }).click();
  await page.waitForSelector('.welcome');
  expect((await page.locator('.welcome h1').innerText()) === 'Tell the Chief what you want built.', 'the welcome is not the one for a computer with projects');
});

await check('an empty start says what to do first', 'empty', async (page) => {
  expect((await page.locator('.welcome h1').innerText()) === 'Add a project, then tell the Chief what you want built.', 'the welcome line is different');
  await page.locator('.welcome').getByRole('button', { name: 'Add project' }).click();
  await page.waitForSelector('dialog[open] .field input');
});

await check('the strip folds away and that is remembered', 'default', async (page) => {
  await page.getByRole('button', { name: 'Hide the projects' }).click();
  expect((await page.locator('.strip').count()) === 0, 'the strip is still there');
  await page.reload();
  await page.waitForSelector('.msg');
  expect((await page.locator('.strip').count()) === 0, 'the fold was not remembered');
  await page.getByRole('button', { name: 'Show the projects' }).click();
  await page.waitForSelector('.strip');
});

await check('the event stream reconnects and catches up', 'default', async (page) => {
  mock.drop();
  await page.waitForTimeout(150);
  mock.say('chief', 'Said while the page was reconnecting.');
  await page.waitForFunction(() => [...document.querySelectorAll('.msg.chief')].some((el) => el.textContent.includes('Said while the page was reconnecting.')), null, { timeout: 5000 });
  mock.say('chief', 'And one over the new stream.');
  await page.waitForFunction(() => [...document.querySelectorAll('.msg.chief')].some((el) => el.textContent.includes('And one over the new stream.')), null, { timeout: 3000 });
});

await check('a message sent while the Chief is busy waits its turn, and is shown as waiting', 'default', async (page) => {
  await box(page).fill('@website first');
  await page.keyboard.press('Enter');
  await page.waitForSelector('.send.stop');
  await box(page).fill('@website second');
  await page.keyboard.press('Enter');
  await page.waitForSelector('.queued');
  expect((await page.locator('.queued').innerText()) === '1 message waiting', `it reads "${await page.locator('.queued').innerText()}"`);
  expect((await page.locator('.msg.user').last().innerText()).includes('second'), 'the second message is not in the chat');
  await page.keyboard.press('Escape'); // stop: the mock drops what waited
  await idle(page);
});

await check('a failed send can be tried again', 'default', async (page) => {
  let fail = true;
  await page.route('**/api/messages', (route) => (route.request().method() === 'POST' && fail ? route.abort() : route.continue()));
  await box(page).fill('@website will fail first');
  await page.keyboard.press('Enter');
  await page.waitForSelector('.msg.failed');
  expect((await page.locator('.failed-text').innerText()).startsWith('Not sent.'), 'the failure is not said');
  fail = false;
  await page.getByRole('button', { name: 'Try again' }).click();
  await page.waitForSelector('.msg.failed', { state: 'detached' });
  await page.waitForSelector('.send.stop');
  expect((await page.locator('.msg.user').last().innerText()).includes('will fail first'), 'the message is not in the chat after trying again');
  await idle(page);
});

await check('losing the program shows a quiet notice, and it goes when the line is back', 'default', async (page) => {
  await page.route('**/api/events', (route) => route.abort());
  mock.drop();
  await page.waitForSelector('.notice', { timeout: 8000 });
  expect((await page.locator('.notice').innerText()).includes('Reconnecting'), 'the notice does not say it is reconnecting');
  await page.unroute('**/api/events');
  await page.waitForSelector('.notice', { state: 'detached', timeout: 20000 });
});

await check('typing and streaming stay quick with a long history on screen', 'long', async (page) => {
  // Put a few hundred messages on screen, then measure a streaming answer and typing.
  const scroller = page.locator('.scroller');
  for (let i = 0; i < 7; i++) {
    const had = await page.locator('.msg').count();
    await scroller.evaluate((el) => { el.scrollTop = 0; });
    await page.waitForFunction((n) => document.querySelectorAll('.msg').length > n, had);
  }
  const shown = await page.locator('.msg').count();
  expect(shown >= 400, `only ${shown} messages on screen`);
  await scroller.evaluate((el) => { el.scrollTop = el.scrollHeight; });
  await page.evaluate(() => {
    window.__long = [];
    new PerformanceObserver((list) => { for (const e of list.getEntries()) window.__long.push(Math.round(e.duration)); }).observe({ entryTypes: ['longtask'] });
  });
  await box(page).fill('@website measure this');
  await page.keyboard.press('Enter');
  await page.waitForSelector('.msg.chief.streaming .md-block');
  // Type while it streams: each key must be on screen within a frame or two.
  const started = Date.now();
  await box(page).pressSequentially('typing while the answer streams', { delay: 0 });
  const perKey = (Date.now() - started) / 31;
  await idle(page);
  const long = await page.evaluate(() => window.__long);
  console.log(`        ${shown} messages on screen; ${perKey.toFixed(1)} ms per key while streaming; long tasks: ${long.length ? long.join(', ') + ' ms' : 'none'}`);
  expect(perKey < 16, `a key took ${perKey.toFixed(1)} ms`);
  expect(long.every((ms) => ms < 120), `a task blocked the page for ${Math.max(...long)} ms`);
});

await browser.close();
await mock.close();

const failed = results.filter(([ok]) => !ok).length;
console.log(`\n${results.length - failed} of ${results.length} checks passed.`);
if (failed) process.exitCode = 1;
