// Compatibility API inside the local QuickJS worker. These are records for
// native widgets. There is no page, browser, network transport or OS bridge.
(() => {
  "use strict";
  let app = {}, data = Object.create(null), plugin, timers = new Map(), nextTimer = 1;
  const actions = new Map(), listeners = new Map(), styles = new Map(), patches = new Map();
  let pending = null, invoking = false, scope = null;
  let messages = [], notice = "", draft = "", changed = false;
  const shorten = (v, n) => String(v ?? "").slice(0, n);
  const storeKey = (ns, k) => JSON.stringify([ns, k]);
  const socket = {
    get connected() { return true; },
    on(event, fn) {
      const handlers = listeners.get(event) || new Set();
      handlers.add(fn);
      listeners.set(event, handlers);
      return socket;
    },
    off(event, fn) { if (fn) listeners.get(event)?.delete(fn); else listeners.delete(event); return socket; },
    once(event, fn) { const once = x => {socket.off(event, once); fn(x);}; return socket.on(event, once); },
    emit() { throw Error("Plugins have read-only channel access"); },
  };
  function makeMessage(m) {
    const children = [];
    const wrap = {insertBefore: insert, appendChild: insert, append: insert, prepend: insert};
    function insert(item) {
      item.remove = () => { const i = children.indexOf(item); if (i >= 0) children.splice(i, 1); };
      if (children.length < 8) children.push(item);
    }
    const stamp = {textContent:m.created_at, parentNode:wrap, getAttribute:name => name === "title" ? m.created_at : null};
    const body = {textContent:m.content, parentNode:wrap};
    const author = {textContent:m.username, parentNode:wrap};
    const parts = new Map([
      [".msg-time", stamp], [".msg-content", body], [".message-content", body], [".msg-body", body],
      [".msg-author", author], [".msg-username", author], [".message-author", author]
    ]);
    return {id:m.id, dataset:{messageId:String(m.id)}, children,
      querySelector(sel) {
        return parts.get(sel) || children.find(c => "." + c.className === sel) || null;
      },
      querySelectorAll(sel) { const child = this.querySelector(sel); return child ? [child] : []; }
    };
  }
  const records = {
    createElement(tag) {
      if (!["span","small","strong","em"].includes(tag)) throw Error("Unsupported element");
      return {textContent:"", className:""};
    },
    querySelectorAll(sel) {
      if (sel === ".message") return messages;
      if (typeof sel !== "string") return [];
      if (/^\.message \.[\w-]+$/.test(sel)) sel = sel.slice(9);
      if (/^\.[\w-]+$/.test(sel)) return messages.map(m=>m.querySelector(sel)).filter(Boolean);
      const match = /^(?:\.message)?\[data-message-id=["']?(\d+)["']?\]$/.exec(sel);
      return match ? messages.filter(m=>String(m.id)===match[1]) : [];
    },
    querySelector(sel) { return this.querySelectorAll(sel)[0] || null; }
  };
  const api = {
    get currentUser(){return app.user;},get channels(){return app.channels||[];},
    get currentChannel(){return app.channel;},socket,
    UI: {
      showToast:msg=>{notice=shorten(msg,240);},
      // Only explicit user actions may ask a question. No startup or
      // background popups, and never a password or arbitrary input field.
      confirm(title, message) {
        if (!invoking || pending || !app.channel) return Promise.resolve(false);
        return new Promise(resolve => {
          pending = {title:shorten(title,80), message:shorten(message,360), resolve};
        });
      }
    },
    Data:{
      load:(ns,k,fallback=null)=>data[storeKey(ns,k)]??fallback,
      save(ns,k,v){data[storeKey(ns,k)]=v;changed=true;},
      delete(ns,k){delete data[storeKey(ns,k)];changed=true;}
    },
    DOM:{addStyle:(id,css)=>styles.set(id,shorten(css,8192)),removeStyle:id=>styles.delete(id),
      query:s=>records.querySelector(s),queryAll:s=>records.querySelectorAll(s)},
    Native:{
      addAction(label,fn){if(typeof fn==="function" && actions.size<12)actions.set(shorten(label,48),fn);},
      removeAction(label){actions.delete(label);},
      setDraft(text){draft=shorten(text,2000);},
      setBadge(id,text){const m=messages.find(x=>x.id===id);if(m)m.badge=shorten(text,60);},
      get messages(){return app.messages||[];}
    },
    Patcher: {
      unpatchAll(id){for(const undo of (patches.get(id)||[]).reverse())undo();patches.delete(id);}
    }
  };
  for (const kind of ["before","after","instead"]) api.Patcher[kind]=(id,obj,name,fn)=>{
    const original=obj[name];
    if(typeof original!=="function")return;
    const wrapper=function(...args){
      if(kind==="before")fn.call(this,args);
      if(kind==="instead")return fn.call(this,args,original.bind(this));
      const result=original.apply(this,args);
      return kind==="after"?(fn.call(this,args,result)??result):result;
    };
    obj[name]=wrapper;
    const undos=patches.get(id)||[];
    undos.push(()=>{if(obj[name]===wrapper)obj[name]=original;});
    patches.set(id,undos);
  };
  function schedule(fn, ms, repeat){
    if(timers.size>=32)throw Error("Timer limit");
    const id=nextTimer++;
    const delay=Math.max(250,Number(ms)||0);
    timers.set(id,{fn,repeat,delay,at:Date.now()+delay});
    return id;
  }
  Object.assign(globalThis,{HavenApi:api,window:globalThis,document:records,
    console:{log(){},info(){},warn(){},debug(){},error(){}},
    setInterval:(fn,t)=>schedule(fn,t,true),setTimeout:(fn,t)=>schedule(fn,t,false),
    clearTimeout:id=>timers.delete(id),clearInterval:id=>timers.delete(id)});
  globalThis.__run = function(input) {
    if(input.snapshot){
      if (scope !== input.scope && pending) {
        pending.resolve(false);
        pending = null;
      }
      scope = input.scope;
      app=input.snapshot;
      messages=app.messages.map(makeMessage);
      globalThis.app={socket,channels:app.channels,user:app.user,currentChannel:app.channel};
    }
    if(input.source){
      data=input.data||Object.create(null);
      const mod={exports:null};
      const loader=new Function("HavenApi","_win","module",input.source+"\n;return typeof start==='function'?{start,stop:typeof stop==='function'?stop:()=>{}}:null;");
      const direct=loader(api,globalThis,mod);
      const klass=mod.exports||globalThis[input.name]||Object.values(globalThis).find(x=>typeof x==="function" && x.prototype?.start);
      plugin=direct||(typeof klass==="function"?new klass():klass);
      if(typeof plugin?.start!=="function")throw Error("Missing start");
      plugin.start();
    } else if(input.snapshot){
      if(typeof plugin?._updateTimestamps==="function")plugin._updateTimestamps();
      if(typeof plugin?.onMessages==="function")plugin.onMessages(app.messages);
    }
    if(input.event) for(const f of listeners.get(input.event)||[])f(input.payload);
    if(input.action) {
      invoking = true;
      try { actions.get(input.action)?.(); } finally { invoking = false; }
    }
    if (typeof input.answer === "boolean" && pending) {
      pending.resolve(input.answer);
      pending = null;
    }
    for(const [id,t] of timers)if(Date.now()>=t.at){
      if(t.repeat)t.at=Date.now()+t.delay;else timers.delete(id);
      t.fn();
    }
    if(input.stop)plugin?.stop?.();
  };
  globalThis.__read = function(){
    const badges={};
    for(const row of messages){
      const label=row.badge||row.children.map(x=>x.textContent).join(" ");
      if(label)badges[row.id]=shorten(label,60);
    }
    const next=timers.size?Math.max(0,Math.min(...Array.from(timers.values(),t=>t.at))-Date.now()):null;
    const question=pending ? {title:pending.title,message:pending.message} : null;
    const out=JSON.stringify({badges,notice,draft,question,actions:[...actions.keys()],data:changed?data:null,next});
    notice=""; draft=""; changed=false;
    return out;
  };
})();
