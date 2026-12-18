'use strict';
// Disposable manual smoke test. No account, fixed port, external assets or server data.
const http = require('node:http');
const html = `<!doctype html>
<meta charset="utf-8"><title>Desktop smoke test</title>
<style>body{background:#131c29;color:#fafbfc;font:19px system-ui;max-width:760px;margin:6% auto;padding:16px}
button,a{display:inline-block;background:#243747;color:#8beacb;padding:10px 15px;border:1px solid #5e7183;border-radius:8px;font:inherit;margin:7px}
output{display:block;margin:18px 0}</style>
<h1>Desktop smoke test</h1>
<p>This local page tests the webview with generated data. It never requests device access.</p>
<output id="storage"></output>
<output id="status"></output>
<output id="permission"></output>
<button id="message">Toggle unread</button><button id="next">Suggest an address</button>
<button id="download">Download sample</button><a href="/sample" download>HTTP download</a>
<a href="https://example.org/" target="_blank" rel="noopener">External link</a>
<output id="voice"></output>
<output id="mode"></output>
<script>
const get=id=>document.getElementById(id);
let count=Number(localStorage.getItem('visits')||0)+1;
localStorage.setItem('visits',String(count));
get('storage').textContent='Profile visits '+count+' · Safe mode '+(sessionStorage.getItem('haven_safe_mode')==='1'?'on':'off');
const desktop=window.havenDesktop;
get('status').textContent=desktop?.isDesktopApp?'Desktop bridge present':'Desktop bridge missing';
(async()=>{
  const api=window.__TAURI_INTERNALS__;
  if(!api)return;
  try {
    await api.invoke('client_state');
    get('permission').textContent='FAIL · manager access granted';
  } catch {
    get('permission').textContent='PASS · manager access denied';
  }
})();
let unread=false;
get('message').onclick=()=>desktop.setUnreadBadge(unread=!unread);
get('next').onclick=()=>desktop.switchServer('https://chat.example/');
get('download').onclick=()=>{
 const link=document.createElement('a');
 link.href=URL.createObjectURL(new Blob(['Haven Client sample\\n'],{type:'text/plain'}));
 link.download='sample.txt';
 document.body.append(link);link.click();link.remove();
 setTimeout(()=>URL.revokeObjectURL(link.href),15000);
};
let changes=0;
window.app={
 voice:{inVoice:true,isMuted:true,isDeafened:false,currentChannel:'fixture',_voiceSessionGeneration:1},
 _toggleMute(){this.voice.isMuted=!this.voice.isMuted;changes++;display()}
};
function display(){get('voice').textContent='Simulated microphone '+(window.app.voice.isMuted?'muted':'open')+' · Changes '+changes}
display();
document.addEventListener('DOMContentLoaded',()=>{
 for(const key of ['mute','deafen']){
   const btn=document.createElement('button');
   btn.id='voice-'+key+'-btn';btn.textContent='Simulate '+key;
   btn.onclick=()=>{if(key==='mute')window.app._toggleMute();else{window.app.voice.isDeafened=!window.app.voice.isDeafened;btn.textContent=window.app.voice.isDeafened?'Deafened':'Simulate deafen'}};
   document.body.append(btn);
 }
});
async function sync(){get('mode').textContent='Push to talk '+((await desktop?.shortcuts?.getConfig())?.ptt?'enabled':'off')}
window.addEventListener('haven-client-hold-mode',sync);sync();
</script>`;
const server=http.createServer((req,res)=>{
  if(req.headers.host !== '127.0.0.1:'+server.address().port){res.writeHead(403);res.end();return;}
  res.setHeader('Cache-Control','no-store');
  res.setHeader('Content-Security-Policy',"default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src ipc: http://ipc.localhost; base-uri 'none'; form-action 'none'");
  switch(new URL(req.url,'http://127.0.0.1').pathname){
    case '/api/health':
      res.setHeader('Content-Type','application/json');res.end(JSON.stringify({name:'Desktop fixture',status:'online'}));return;
    case '/app.html':
    case '/':
      res.setHeader('Content-Type','text/html; charset=utf-8');res.end(html);return;
    case '/sample':
      res.setHeader('Content-Type','application/octet-stream');
      res.setHeader('Content-Disposition','attachment; filename="sample.txt"');
      res.end('Haven Client sample\n');return;
    default: res.writeHead(404);res.end();
  }
});
server.listen(0,'127.0.0.1',()=>console.log('Local fixture at http://127.0.0.1:'+server.address().port));
