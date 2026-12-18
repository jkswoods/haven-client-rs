'use strict';
// Manager view tests. The native IPC contract is stubbed in the browser only.
// Network requests are prohibited so address validation never touches a real server.
const assert = require('node:assert/strict');
const path = require('node:path');
const fs = require('node:fs');
const {pathToFileURL} = require('node:url');
const {chromium} = require('playwright');
const out = process.env.SCREENSHOT_DIR;
if (out) fs.mkdirSync(out,{recursive:true});

async function test(browser) {
  const page = await browser.newPage({ viewport:{width:1080,height:720},reducedMotion:'reduce' });
  page.setDefaultTimeout(4500);
  const errors = [];
  page.on('pageerror',e => errors.push(e.message));
  page.on('console',e => { if (['warning','error'].includes(e.type())) errors.push(e.text()); });
  await page.route(/^https?:/, r => { errors.push('Unexpected network request'); return r.abort(); });
  await page.addInitScript(() => {
    window.answers = [];
    const state = {servers:[],preferences:{},version:'0.0.1',trayReady:true,keysReady:true,autostart:false};
    window.__TAURI_INTERNALS__ = {async invoke(action,args) {
      const find = () => state.servers.find(s=>s.id===args.id);
      switch (action) {
        case 'client_state': return structuredClone(state);
        case 'answer_navigation': window.answers.push(args.approved); return args.approved ? 'https://link.example' : null;
        case 'connect_server': {
          if (args.address === 'invalid') throw 'Invalid address.';
          if (args.address.startsWith('http:') && !args.allowHttp) throw 'confirm-http';
          let p = state.servers.find(s=>s.origin===args.address);
          if (!p) {
            p = {id:'id'+state.servers.length,name:'<img src=x onerror="alert(1)">',origin:args.address,remembered:args.remember};
            state.servers.push(p);
          }
          p.open = true;
          p.safe = args.safe;
          return p.id;
        }
        case 'save_preferences': Object.assign(state,args); return;
        case 'rename_server': find().name = args.name; return;
        case 'close_server':
          if (find().remembered) find().open = false;
          else state.servers = state.servers.filter(p=>p.id!==args.id);
          return;
        case 'forget_server': state.servers = state.servers.filter(p=>p.id!==args.id);return;
        default: throw new Error('Unexpected test call ' + action);
      }
    }};
  });
  await page.goto(pathToFileURL(path.resolve(__dirname,'../ui/index.html')).href);
  await page.evaluate(() => document.fonts.ready);
  const id = name => page.locator('#'+name);
  const shot = async name => {
    if (!out) return;
    await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() => resolve()))));
    await page.screenshot({path:path.join(out,name+'.png'),animations:'disabled'});
  };
  const visible = name => id(name).waitFor({state:'visible'});
  const hidden = name => id(name).waitFor({state:'hidden'});
  const click = name => id(name).click();
  assert.equal(await page.title(),'Haven Client');
  assert.equal(await id('connect-title').innerText(),'Connect to a server');
  assert.equal(await id('address').inputValue(),'');
  assert.equal(await id('servers').innerText(),'');
  assert.equal(await page.locator('img').evaluateAll(img=>img.every(n=>n.naturalWidth>0)),true);
  for (const [width,height] of [[1536,1024],[1080,720],[820,640],[680,490],[390,844]]) {
    await page.setViewportSize({width,height});
    const check = await page.evaluate(()=> {
      const main = document.querySelector('main');
      const btn = document.querySelector('#connect-btn').getBoundingClientRect();
      return [main.scrollWidth-main.clientWidth,document.body.scrollWidth-innerWidth,btn.bottom<=innerHeight];
    });
    assert.deepEqual(check,[0,0,true],'fit at '+width);
    await shot('welcome-'+width);
  }
  await click('menu-button');
  await click('settings-tab');
  await visible('settings');
  await shot('mobile-settings');
  await page.setViewportSize({width:1080,height:720});
  await click('connect-tab');
  await click('connect-btn');
  await visible('connect-error');
  await id('address').fill('invalid');
  await click('connect-btn');
  assert.match(await id('connect-error').innerText(),/Invalid/);
  await id('address').fill('http://chat.example');
  await click('connect-btn');
  await visible('question');
  await page.keyboard.press('Escape');
  await hidden('question');
  await id('address').fill('https://chat.example');
  await page.keyboard.press('Enter');
  await visible('profile');
  assert.equal(await page.locator('#servers img').count(),0);
  assert.match(await id('profile-name').innerText(),/^<img/);
  await id('alias').fill('Test server');
  await click('rename');
  await page.getByRole('heading',{name:'Test server'}).waitFor();
  await shot('profile');
  await click('safe');
  await click('accept');
  await page.getByText('Session open · Safe mode',{exact:true}).waitFor();
  await click('disconnect');
  await click('accept');
  await hidden('disconnect');
  await click('forget');
  await click('accept');
  await visible('connect');
  assert.equal(await id('servers').innerText(),'');
  await id('address').fill('https://temporary.example');
  await click('remember');
  await visible('temporary-note');
  await click('connect-btn');
  await visible('profile');
  assert.equal(await id('saved-options').isVisible(),false);
  await click('disconnect');
  await click('accept');
  await visible('connect');
  await click('settings-tab');
  await shot('settings');
  assert(await id('previews').isDisabled());
  await click('notifications');
  await click('previews');
  await click('connect-tab');
  await click('settings-tab');
  assert(await id('previews').isChecked());
  assert.equal(await id('check-update').isVisible(),false);
  await page.locator('#keys summary').click();
  const record=page.locator('[data-binding=hold]');
  await record.click();
  await page.keyboard.press('z');
  assert.match(await id('key-hint').innerText(),/function key/);
  await page.keyboard.press('Escape');
  assert.match(await record.innerText(), /Space/);
  await record.click();
  await page.keyboard.press('F7');
  await page.waitForFunction(()=>document.querySelector('[data-binding=hold]').textContent==='F7');
  await id('hold-mode').selectOption('talk');
  await click('shortcuts');
  await click('connect-tab');await click('settings-tab');
  assert.equal(await id('hold-mode').inputValue(),'talk');
  assert.equal(await record.innerText(),'F7');
  assert(await id('shortcuts').isChecked());
  await id('key-reset').scrollIntoViewIfNeeded();
  await shot('shortcuts');
  await click('key-reset');
  await page.waitForFunction(()=>document.querySelector('#hold-mode').value==='off');
  assert.match(await record.innerText(), /Space/);
  const review = () => page.evaluate(()=>window.dispatchEvent(new CustomEvent('review-navigation',{
    detail:{id:'request',title:'Switch server?',description:'Review the example address.',confirm:'Review address'}
  })));
  await review();
  await visible('question');
  await page.keyboard.press('Escape');
  await hidden('question');
  await page.waitForFunction(()=>window.answers.length===1);
  await visible('settings');
  await review();
  await visible('question');
  await click('accept');
  await visible('connect');
  assert.equal(await id('address').inputValue(),'https://link.example');
  assert.deepEqual(await page.evaluate(()=>window.answers),[false,true]);
  assert.equal(await id('servers').innerText(),'');
  assert.deepEqual(errors,[]);
  console.log('PASS · desktop, compact and mobile sizing, assets, error states, HTTP cancellation, escaped names, safe mode, aliases, forget, temporary sessions, settings, key recording, address review and console.');
}
(async()=>{
  const browser = await chromium.launch({headless:true,args:['--disable-gpu'],executablePath:process.env.CHROME_PATH||undefined});
  try { await test(browser); } finally { await browser.close(); }
})().catch(e=>{console.error(e);process.exitCode=1;});
