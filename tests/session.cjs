'use strict';
const {test}=require('node:test');
const assert=require('node:assert/strict');
const vm=require('node:vm');
const fs=require('node:fs');
const path=require('node:path');
const source=fs.readFileSync(path.join(__dirname,'../src/session.js'),'utf8');
function session(mode='off', query='') {
  const calls=[], storage=new Map(), timers=new Map();
  let nextId=1;
  const w=new EventTarget();
  const document=new EventTarget();
  const navigator={userActivation:{isActive:false}};
  const voice={inVoice:true,isMuted:true,isDeafened:false,currentChannel:'A',_voiceSessionGeneration:1};
  w.app={voice,_toggleMute(){voice.isMuted=!voice.isMuted;}};
  w.__TAURI_INTERNALS__={invoke:async (cmd,args)=>{calls.push([cmd,args]);}};
  const ctx=vm.createContext({
    window:w, document,navigator, URL,Event,EventTarget,
    location:{href:'https://chat.example/app.html'+query},
    sessionStorage:{setItem:(k,v)=>storage.set(k,v),removeItem:k=>storage.delete(k)},
    holdMode:mode, enabled:false,platformName:'test',clientVersion:'1.0.0',
    setTimeout:(fn,ms)=>{const id=nextId++;timers.set(id,{fn,ms});return id;},
    clearTimeout:id=>timers.delete(id)
  });
  vm.runInContext('(()=>{\n'+source+'\n})()',ctx);
  function fire(type,detail){const e=new Event('haven-client-'+type);e.detail=detail;w.dispatchEvent(e);}
  function tick(ms){for(const [id,t] of timers){if(t.ms<=ms){timers.delete(id);t.fn();}}}
  return {w,voice,calls,storage,fire,tick,navigator,api:w.havenDesktop,hold:value=>fire('hold',value)};
}
test('safe mode, explicit notification opt-in and no manager accessors',async()=>{
  const s=session('off','?haven-safe-mode=1');
  assert.equal(s.storage.get('haven_safe_mode'),'1');
  assert.equal(await s.api.getVersion(),'1.0.0');
  for(const name of ['getServerHistory','addServerHistory','prefs','appActivity','startHost','open','readFile','saveImage']) {
    assert.equal(s.api[name],undefined);
  }
  assert(Object.isFrozen(s.api));
  assert.equal(s.api.shortcuts.setConfig,undefined);
  assert.equal(await s.w.Notification.requestPermission(),'denied');
  s.api.notify('hello','body');
  assert.equal(s.calls.length,0);
  s.fire('notices',true);
  const notice=new s.w.Notification('x'.repeat(700),{body:'y'.repeat(900)});
  assert.equal(notice.title.length,128);
  assert.equal(notice.body.length,300);
  assert.equal(s.calls[0][0],'server_notice');
  assert.equal(await s.w.Notification.requestPermission(),'granted');
  s.fire('notices',false);
  s.api.notify('later');
  assert.equal(s.calls.length,1);
});
test('badge changes coalesce and switch suggestions require a user gesture',()=>{
  const s=session();
  s.api.setUnreadBadge(true);s.api.setUnreadBadge(false);s.tick(400);
  assert.equal(s.calls.length,1);
  assert.equal(s.calls[0][0],'server_badge');
  assert.equal(s.calls[0][1].unread,false);
  s.api.switchServer('chat.example');
  assert.equal(s.calls.length,1);
  s.navigator.userActivation.isActive=true;
  s.api.switchServer('a'.repeat(2049));s.api.switchServer('chat.example');
  assert.equal(s.calls.length,2);
  assert.equal(s.calls[1][0],'server_switch');
  assert.equal(s.calls[1][1].address,'chat.example');
});
test('push to talk guards listener mode, deafen, duplicate press and missed key-up',async()=>{
  const s=session('talk');
  assert.equal((await s.api.shortcuts.getConfig()).ptt,'enabled');
  s.hold(true);s.hold(true);assert(!s.voice.isMuted);
  s.hold(false);assert(s.voice.isMuted);
  s.voice.isListenerOnly=true;s.hold(true);assert(s.voice.isMuted);
  s.voice.isListenerOnly=false;s.voice.isDeafened=true;s.hold(true);assert(s.voice.isMuted);
  s.voice.isDeafened=false;s.hold(true);s.tick(90000);assert(s.voice.isMuted);
  s.hold(true);s.fire('hold-mode','off');assert(s.voice.isMuted);
  s.hold(true);assert(s.voice.isMuted);
  assert.equal((await s.api.shortcuts.getConfig()).ptt,'');
});
test('push to mute respects prior mute and never unmutes a new call',()=>{
  const s=session('mute');
  s.hold(true);s.hold(false);assert(s.voice.isMuted);
  s.voice.isMuted=false;
  s.hold(true);assert(s.voice.isMuted);s.hold(false);assert(!s.voice.isMuted);
  s.hold(true);s.voice._voiceSessionGeneration++;s.hold(false);assert(s.voice.isMuted);
  const events=[];s.w.app._pushToMute=held=>events.push(held);
  s.hold(true);s.hold(false);assert.deepEqual(events,[true,false]);
  s.hold(true);s.voice.currentChannel='B';s.hold(false);assert.deepEqual(events,[true,false,true]);
  s.voice.inVoice=false;s.hold(true);assert.equal(events.length,3);
});
