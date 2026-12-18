// Injected in the top-level server page only. Preserve the web client's plugin loader,
// themes, voice engine and access to the WebRTC APIs supported by this webview.
const invoke = window.__TAURI_INTERNALS__?.invoke;
if (!invoke) return;
const requested = new URL(location.href).searchParams.get('haven-safe-mode');
try {
  if (requested === '1') sessionStorage.setItem('haven_safe_mode', '1');
  if (requested === '0') sessionStorage.removeItem('haven_safe_mode');
} catch { /* Browser storage may be disabled. */ }
window.addEventListener('haven-client-notices', (event) => { enabled = event.detail === true; });
// Bind a held shortcut to one voice session. Never start a call, grant a
// device permission, clear deafen or unmute a different call on key-up.
let held = null;
function toggleMic() {
  if (typeof window.app?._toggleMute === 'function') window.app._toggleMute();
  else document.getElementById('voice-mute-btn')?.click();
}
function releaseVoiceKey() {
  const previous = held;
  if (!previous) return;
  held = null;
  clearTimeout(previous.timer);
  const voice = window.app?.voice;
  if (!voice?.inVoice || voice !== previous.voice || voice.currentChannel !== previous.channel ||
      voice._voiceSessionGeneration !== previous.generation) return;
  if (previous.mode === 'talk') {
    if (!voice.isMuted) toggleMic();
  } else if (typeof window.app._pushToMute === 'function') {
    window.app._pushToMute(false);
  } else if (voice.isMuted && !previous.muted && !voice.isDeafened && !voice.isListenerOnly) {
    toggleMic();
  }
}
window.addEventListener('haven-client-hold', event => {
  if (event.detail !== true) return releaseVoiceKey();
  const voice = window.app?.voice;
  if (held || holdMode === 'off' || !voice?.inVoice || voice.isListenerOnly || voice.isDeafened) return;
  held = {voice, mode:holdMode, channel:voice.currentChannel, generation:voice._voiceSessionGeneration, muted:voice.isMuted};
  if (holdMode === 'talk') {
    // Silence the mic even when a sleeping system loses the key-up event.
    held.timer = setTimeout(releaseVoiceKey, 90000);
    if (voice.isMuted) toggleMic();
  } else if (typeof window.app._pushToMute === 'function') {
    window.app._pushToMute(true);
  } else if (!voice.isMuted) toggleMic();
});
window.addEventListener('haven-client-hold-mode', event => {
  if (!['talk','mute','off'].includes(event.detail) || holdMode === event.detail) return;
  releaseVoiceKey();
  holdMode = event.detail;
  const voice = window.app?.voice;
  if (holdMode === 'talk' && voice?.inVoice && !voice.isMuted) toggleMic();
});
window.addEventListener('pagehide', () => {
  if (held?.mode === 'talk') releaseVoiceKey();
});

class DesktopNotice extends EventTarget {
  static get permission() { return enabled ? 'granted' : 'denied'; }
  static requestPermission(cb) {
    const answer = DesktopNotice.permission;
    if (typeof cb === 'function') cb(answer);
    return Promise.resolve(answer);
  }
  constructor(title, opts = {}) {
    super();
    this.title = String(title).slice(0, 128);
    this.body = String(opts.body || '').slice(0, 300);
    if (enabled) {
      invoke('server_notice', {title: this.title, body: this.body}).catch(() => {
        this.dispatchEvent(new Event('error'));
      });
    }
  }
  close() { this.dispatchEvent(new Event('close')); }
}
try { Object.defineProperty(window, 'Notification', {value: DesktopNotice, configurable: true}); }
catch { /* Keep the system webview's implementation if it can't be changed. */ }
// Advertise only the desktop features we implement. In particular, never send a
// server the user's list of other servers, local files or keyboard bindings.
let badgeTimer;
const desktop = Object.freeze({
  isDesktopApp: true,
  pageFocusFollowsWindow: true,
  shortcuts: Object.freeze({
    getConfig: async () => ({ptt:holdMode === 'talk' ? 'enabled' : '', pttMode:'hold'})
  }),
  platform: platformName,
  getVersion: async () => clientVersion,
  setUnreadBadge: value => {
    clearTimeout(badgeTimer);
    badgeTimer = setTimeout(() => invoke('server_badge', {unread:!!value}).catch(() => {}), 400);
  },
  switchServer: address => {
    if (typeof address !== 'string' || address.length > 2048 ||
        (navigator.userActivation && !navigator.userActivation.isActive)) return;
    invoke('server_switch', {address}).catch(() => {});
  },
  notify: (title, body) => { new DesktopNotice(title, {body}); },
});
Object.defineProperty(window, 'havenDesktop', { value:desktop, configurable:true });
document.addEventListener('DOMContentLoaded', () => {
  document.documentElement.setAttribute('data-desktop-app', 'true');
  // Haven's bundled settings for Electron use a different process API. Keep
  // these sections navigable but direct users to the native settings menu.
  for (const name of ['section-desktop-app', 'section-desktop-shortcuts']) {
    const section = document.getElementById(name);
    if (!section) continue;
    const note = document.createElement('p');
    note.className = 'settings-desc';
    const key = platformName === 'darwin' ? '⌘ ,' : 'Ctrl + ,';
    note.textContent = 'Open Haven Client → Settings (' + key + ') to manage desktop preferences and shortcuts.';
    const title = section.querySelector('h5');
    section.replaceChildren(...(title ? [title, note] : [note]));
  }
  const style = document.createElement('style');
  style.textContent = '#pref-force-sdr-row,#pref-disable-gpu-vsync-row,#pref-unlimit-frame-rate-row {display:none!important}';
  document.head.appendChild(style);
}, {once:true});
