'use strict';
const $ = (id) => document.getElementById(id);
const invoke = (method, args = {}) => {
  const bridge = window.__TAURI_INTERNALS__;
  if (!bridge) return Promise.reject('Open the desktop application to connect.');
  return bridge.invoke(method, args);
};
const preferences = ['tray','restore','notifications','previews','badges','shortcuts','autoUpdate'];
let state = {servers: [],preferences: {}};
let section = 'connect', selected = null, busy = false, timer, revision = 0;
const current = () => state.servers.find(s => s.id === selected);
const message = e => typeof e === 'string' && e.length < 320 ? e : 'Couldn’t complete this action. Please try again.';

function toast(text) {
  clearTimeout(timer);
  $('toast').textContent = text;
  $('toast').hidden = false;
  timer = setTimeout(() => { $('toast').hidden = true; }, 4200);
}
function error(place, text = '') {
  const node = $(place + '-error');
  node.textContent = text;
  node.hidden = !text;
  if (text) node.scrollIntoView({block: 'nearest'});
}
function ask(title, description, confirmLabel, destructive = false) {
  const dialog = $('question');
  $('question-title').textContent = title;
  $('question-text').textContent = description;
  $('accept').textContent = confirmLabel;
  $('accept').classList.toggle('danger',destructive);
  dialog.returnValue = '';
  return new Promise(resolve => {
    dialog.addEventListener('close', () => resolve(dialog.returnValue === 'ok'), {once:true});
    dialog.showModal();
  });
}
function menu(open) {
  $('sidebar').classList.toggle('expanded', open);
  $('shade').hidden = !open;
  $('menu-button').setAttribute('aria-expanded', String(open));
  if (open) $('connect-tab').focus();
}
function navigate(next, id = null) {
  clearTimeout(timer);
  $('toast').hidden = true;
  if (recording) cancelRecording();
  section = next;
  selected = id;
  menu(false);
  for (const name of ['connect', 'profile', 'settings']) $(name).hidden = name !== next;
  $('connect-tab').toggleAttribute('aria-current',next === 'connect');
  $('settings-tab').toggleAttribute('aria-current',next === 'settings');
  if (next !== 'profile') $(next + '-tab').setAttribute('aria-current', 'page');
  document.querySelector('main').scrollTop = 0;
  error(next);
  renderServers();
  if (next === 'profile') {
    renderProfile(true);
    $('profile-name').focus();
  } else if (next === 'settings') {
    renderSettings();
    $('settings-title').focus();
  }
}
function initials(name) { return Array.from(name)[0]?.toUpperCase() || '?'; }
function renderServers() {
  const list = $('servers');
  const fragment = document.createDocumentFragment();
  for (const s of state.servers) {
    const row = document.createElement('div');
    row.className = 'server-row' + (s.open ? ' running' : '');
    if (selected === s.id) row.setAttribute('aria-current','page');
    // Only static SVG and markup here. Never interpolate server-provided HTML.
    row.innerHTML = '<button class="rail-link"><span class="avatar" aria-hidden="true"></span><span class="server-name"></span></button><button class="icon"><svg><use href="#dots"/></svg></button>';
    const [launch, options] = row.querySelectorAll('button');
    launch.querySelector('.avatar').textContent = initials(s.name);
    const label = s.name + (s.remembered ? '' : ' · Temporary');
    launch.querySelector('.server-name').textContent = label;
    if (s.unread) row.classList.add('unread');
    launch.title = s.origin;
    launch.setAttribute('aria-label', 'Open ' + label + (s.unread ? ', unread messages' : ''));
    options.title = 'Manage ' + label;
    options.setAttribute('aria-label', options.title);
    launch.addEventListener('click', () => {
      if (busy) return;
      navigate('profile',s.id);
      connect(s.origin, s.remembered, s.safe, 'profile');
    });
    options.addEventListener('click', () => navigate('profile',s.id));
    fragment.append(row);
  }
  list.replaceChildren(fragment);
}
function renderProfile(initial = false) {
  const server = current();
  if (!server) return navigate('connect');
  $('profile-name').textContent = server.name;
  $('profile-icon').textContent = initials(server.name);
  $('profile-origin').textContent = server.origin;
  $('profile-status').textContent = (server.open ? 'Session open' : 'Session closed') +
    (server.safe ? ' · Safe mode' : '') + (!server.remembered ? ' · Temporary' : '');
  $('launch').textContent = server.open ? 'Show window' : 'Open server';
  $('safe').textContent = server.safe ? 'Return to normal mode' : 'Open in safe mode';
  $('disconnect').hidden = !server.open;
  $('saved-options').hidden = !server.remembered;
  if (initial || document.activeElement !== $('alias')) $('alias').value = server.name;
  $('rename').disabled = busy || $('alias').value.trim() === server.name;
}
function renderSettings() {
  for (const key of preferences) $(key).checked = !!state.preferences[key];
  displayKeys();
  $('autostart').checked = !!state.autostart;
  $('tray').disabled = !state.trayReady;
  $('tray-note').textContent = state.trayReady ?
    'Keep calls and server sessions running when you close a window.' : 'The system tray is unavailable.';
  $('previews').disabled = !$('notifications').checked;
  $('keys-error').hidden = !state.preferences.shortcuts || state.keysReady;
  $('version').textContent = state.version ? 'v' + state.version : '';
  $('check-update').hidden = $('auto-check').hidden = !state.updater;
  if (!state.updater) $('update-note').textContent = 'This build has no signed update channel.';
  $('host-form').hidden = !!state.hosting;
  $('host-active').hidden = !state.hosting;
  $('host-origin').textContent = state.hosting || '';
}
async function refresh() {
  const ticket = ++revision;
  try {
    const result = await invoke('client_state');
    if (ticket !== revision) return;
    state = result;
    renderServers();
    if (section === 'profile') renderProfile();
    if (section === 'settings') renderSettings();
  } catch (e) {
    if (window.__TAURI_INTERNALS__) toast(message(e));
  }
}

async function run(place, task) {
  if (busy) return;
  busy = true;
  const pane = $(place === 'host' ? 'settings' : place);
  const controls = [...pane.querySelectorAll('button:not(:disabled),input:not(:disabled),select:not(:disabled)')];
  for (const node of controls) node.disabled = true;
  error(place);
  try { return await task(); }
  catch (e) {
    if (pane.hidden) toast(message(e));
    else error(place,message(e));
  } finally {
    for (const node of controls) node.disabled = false;
    busy = false;
    await refresh();
  }
}
async function connect(address, remember, safe, place) {
  if (busy) return;
  if (!address.trim()) {
    $('address').setAttribute('aria-invalid','true');
    error('connect','Enter a server address first.');
    $('address').focus();
    return;
  }
  const btn = $('connect-btn');
  await run(place, async () => {
    btn.setAttribute('aria-busy','true');
    btn.querySelector('span').textContent = 'Connecting';
    try {
      const params = {address,remember,safe,allowHttp:false};
      let id;
      try { id = await invoke('connect_server',params); }
      catch (e) {
        if (e !== 'confirm-http') throw e;
        if (!await ask('Use an unencrypted connection?',
          'HTTP can expose passwords and messages to others on the network. Calls and encryption may be unavailable. Use HTTPS whenever possible.',
          'Connect using HTTP',true)) return;
        id = await invoke('connect_server',{...params,allowHttp:true});
      }
      $('address').value = '';
      // A simultaneous window-created event may have started another refresh.
      // Read a fresh snapshot before selecting the new profile.
      const connected = await invoke('client_state');
      ++revision;
      state = connected;
      if (state.servers.some(s => s.id === id)) navigate('profile',id);
    } finally {
      btn.removeAttribute('aria-busy');
      btn.querySelector('span').textContent = 'Connect';
    }
  });
}
$('connect-form').addEventListener('submit', e => {
  e.preventDefault();
  connect($('address').value,$('remember').checked,false,'connect');
});
$('remember').addEventListener('change', () => {
  $('temporary-note').hidden = $('remember').checked;
});
$('address').addEventListener('input', () => {
  $('address').removeAttribute('aria-invalid');
  error('connect');
});
$('add').onclick = () => {
  navigate('connect');
  $('address').value = '';
  $('address').removeAttribute('aria-invalid');
  $('remember').checked = true;
  $('temporary-note').hidden = true;
  $('address').focus();
};
$('connect-tab').onclick = () => { navigate('connect'); $('address').focus(); };
$('settings-tab').onclick = () => navigate('settings');
$('menu-button').onclick = () => menu(true);
$('shade').onclick = () => menu(false);
window.addEventListener('keydown', e => {
  if (e.key === 'Escape' && !$('shade').hidden) { menu(false); $('menu-button').focus(); }
});
window.matchMedia('(max-width: 660px)').addEventListener('change', () => menu(false));
$('launch').onclick = () => {
  const s = current(); if (s) connect(s.origin,s.remembered,s.safe,'profile');
};
$('safe').onclick = async () => {
  const s = current();
  if (!s || (s.open && !await ask('Reload this session?', 'Switching modes ends any call in this window and reloads the server.','Reload'))) return;
  connect(s.origin, s.remembered, !s.safe, 'profile');
};
$('alias').oninput = () => {
  const name = $('alias').value.trim();
  $('rename').disabled = !name || name === current()?.name;
};
$('rename-form').onsubmit = e => {
  e.preventDefault();
  run('profile',async () => {
    await invoke('rename_server',{id:selected,name:$('alias').value});
    toast('Display name saved.');
  });
};
$('disconnect').onclick = () => run('profile',async () => {
  const server = current();
  if (!server) return;
  const title = server.remembered ? 'Close this session?' : 'Close temporary session?';
  const detail = server.remembered ? 'This ends any call in this window. Your saved sign-in stays on this device.' :
    'This ends any call and clears this temporary profile, including its local encryption keys. Back up any keys you need first.';
  if (!await ask(title, detail, 'Close session', true)) return;
  await invoke('close_server',{id:server.id});
});
$('forget').onclick = () => run('profile', async () => {
  const server = current();
  if (!server) return;
  if (server.open) throw 'Close the session before forgetting this server.';
  if (!await ask('Forget ' + server.name + '?', 'This deletes its local sign-in, preferences and encryption keys. Make sure you have backed up any keys you need. This cannot be undone.', 'Forget server',true)) return;
  await invoke('forget_server',{id:server.id});
  navigate('connect');
  toast('Server removed from this device.');
});
const defaults = {mute:'Ctrl+Alt+M', deafen:'Ctrl+Alt+D', focus:'Ctrl+Alt+H', hold:'Ctrl+Alt+Space', mode:'off'};
const bindings = () => ({...defaults, ...state.preferences.bindings});
let recording = null;
function displayKeys() {
  const keys = bindings();
  $('hold-mode').value = keys.mode;
  for (const button of document.querySelectorAll('[data-binding]')) {
    const active = button === recording;
    const key = keys[button.dataset.binding].split('+').join(' + ');
    button.textContent = active ? 'Press keys…' : key;
    button.setAttribute('aria-pressed', String(active));
    button.setAttribute('aria-label', button.dataset.title + ' · ' + button.textContent);
  }
}
function cancelRecording() {
  recording = null;
  $('key-hint').textContent = 'Choose a shortcut, then press a function key or use Ctrl or Alt with a letter, number or Space. Escape cancels.';
  displayKeys();
}
function saveSettings(nextKeys = bindings()) {
  return run('settings', async () => {
    const values = Object.fromEntries(preferences.map(k => [k,$(k).checked]));
    values.bindings = nextKeys;
    await invoke('save_preferences',{preferences:values,autostart:$('autostart').checked});
  });
}
for (const button of document.querySelectorAll('[data-binding]')) {
  button.onclick = () => {
    if (button === recording) return cancelRecording();
    recording = button;
    button.focus();
    displayKeys();
  };
  button.addEventListener('blur', () => { if (recording === button) cancelRecording(); });
  button.addEventListener('keydown', event => {
    if (button !== recording) return;
    if (event.key === 'Tab') return cancelRecording();
    event.preventDefault();
    event.stopPropagation();
    if (event.key === 'Escape') return cancelRecording();
    if (event.repeat || ['Alt','Control','Shift','Meta'].includes(event.key)) return;
    const key = event.code.replace(/^(Key|Digit)/,'');
    if (event.metaKey || (!/^F(?:[1-9]|1[0-9]|20)$/.test(key) &&
        (!(event.ctrlKey || event.altKey) || !/^(?:[A-Z0-9]|Space)$/.test(key)))) {
      $('key-hint').textContent = 'Use a function key, or hold Ctrl or Alt with a letter, number or Space.';
      return;
    }
    const value = [event.ctrlKey && 'Ctrl', event.altKey && 'Alt', event.shiftKey && 'Shift', key].filter(Boolean).join('+');
    const next = {...bindings(), [button.dataset.binding]:value};
    cancelRecording();
    saveSettings(next);
  });
}
$('key-reset').onclick = () => saveSettings(defaults);
$('hold-mode').onchange = () => saveSettings({...bindings(),mode:$('hold-mode').value});
for (const key of [...preferences,'autostart']) $(key).onchange = () => saveSettings();
$('check-update').onclick = () => run('settings',async () => {
  $('update-note').textContent = 'Checking for updates…';
  try { $('update-note').textContent = await invoke('check_update'); }
  catch (e) { $('update-note').textContent = message(e); }
});
$('host-form').onsubmit = e => {
  e.preventDefault();
  run('host',async () => {
    $('host-start').textContent = 'Starting…';
    try {
      const origin = await invoke('start_host',{port:Number($('port').value)});
      if (origin) toast('Local server is ready.');
    } finally { $('host-start').textContent = 'Choose server folder…'; }
  });
};
$('host-connect').onclick = () => connect(state.hosting,true,false,'host');
$('host-stop').onclick = () => run('host',async () => {
  if (await ask('Stop local server?', 'All sessions connected to this local server will disconnect.', 'Stop server',true)) await invoke('stop_host');
});
$('quit').onclick = () => invoke('quit_client').catch(e => toast(message(e)));
window.addEventListener('client-changed',refresh);
window.addEventListener('review-navigation', async event => {
  const {id, title, description, confirm} = event.detail;
  try {
    const approved = !busy && !$('question').open && await ask(title, description, confirm);
    const address = await invoke('answer_navigation',{id,approved});
    if (!approved || !address) return;
    navigate('connect');
    $('address').value = address;
    $('address').removeAttribute('aria-invalid');
    $('address').focus();
  } catch (e) { toast(message(e)); }
});
window.addEventListener('open-settings',() => navigate('settings'));
window.addEventListener('restore-failed',() => toast('Couldn’t reopen the last server. Select it to try again.'));
window.addEventListener('focus', () => { if (!busy) refresh(); });
refresh();
