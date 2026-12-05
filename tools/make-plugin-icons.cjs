// Renders the key images of the OBS, Home Assistant, mail & calendar, AudioSwitcher, HTTP, media, system monitor, mixer, VoiceMeeter, Twitch, YouTube, lights, MQTT, Teams, timer, GitHub, MIDI, Spotify, AudioRouter and headset plugins (144×144 PNG).
//
// Usage: NODE_PATH=$(npm root -g) node tools/make-plugin-icons.cjs
// Output: plugins/<name>/<uuid>.sdPlugin/imgs/<icon>.png
const fs = require('fs');
const path = require('path');
const { chromium } = require('playwright');

// OBS: text badges (like the scene dock); off = dark, on = filled colour.
const badge = (text, color, on) => `
  <div style="width:144px;height:144px;display:flex;align-items:center;justify-content:center;
    background:${on ? `radial-gradient(120% 90% at 50% 0%, ${color} 0%, color-mix(in srgb, ${color} 55%, #000) 100%)` : '#17181c'}">
    <div style="margin-top:-18px;padding:10px 14px;border-radius:12px;border:3px solid ${on ? '#fff' : color};
      font:700 30px/1 'Geist Mono','DejaVu Sans Mono',monospace;letter-spacing:1px;color:${on ? '#fff' : color}">${text}</div>
  </div>`;
const OBS = {
  plugin: badge('OBS', '#9aa4ff', true),
  'link-off': badge('LINK', '#7d8590', false), link: badge('LINK', '#3fb950', true),
  rec: badge('REC', '#ff6b6b', false), 'rec-on': badge('REC', '#e5484d', true),
  live: badge('LIVE', '#ff6b9a', false), 'live-on': badge('LIVE', '#e5484d', true),
  scene: badge('SCN', '#a78bfa', false), 'scene-on': badge('SCN', '#7c5cff', true),
  'source-off': badge('SRC', '#5fd3c6', false), source: badge('SRC', '#1f9e8f', true),
  'filter-off': badge('FLT', '#f0a35e', false), filter: badge('FLT', '#d9822b', true),
  audio: badge('AUD', '#5fd38a', false), 'audio-off': badge('MUTE', '#e5484d', true),
  studio: badge('STD', '#f5b841', false), 'studio-on': badge('STD', '#c98a00', true),
  transition: badge('TRN', '#7aa7ff', false), 'transition-on': badge('TRN', '#3b6fe0', true),
  cpu: badge('CPU', '#9aa4b2', false),
  replay: badge('RPL', '#c9a0ff', false), 'replay-on': badge('RPL', '#8a4fe0', true),
  vcam: badge('CAM', '#6fd0ff', false), 'vcam-on': badge('CAM', '#1f8fd0', true),
  macro: badge('MAC', '#ff8fd0', false),
};

// Line icons; Home Assistant uses HA blue / active yellow.
const icon = (svg, on, [bg, fg] = on ? ['#3a2f05', '#ffd34d'] : ['#0f2233', '#5bc4ff']) => {
  return `<div style="width:144px;height:144px;display:flex;align-items:center;justify-content:center;color:${fg};
    background:radial-gradient(120% 90% at 50% 0%, color-mix(in srgb, ${fg} 18%, ${bg}) 0%, ${bg} 70%)">
    <svg width="64" height="64" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75"
      stroke-linecap="round" stroke-linejoin="round" style="margin-top:-18px">${svg}</svg></div>`;
};
const HOUSE = '<path d="M3 11l9-7 9 7"/><path d="M5 10v10h14V10"/><path d="M10 20v-6h4v6"/>';
const POWER = '<path d="M12 3v9"/><path d="M6.3 6.3a8 8 0 1 0 11.4 0"/>';
const BULB = '<path d="M9 18h6M10 21h4"/><path d="M12 3a6 6 0 0 0-3.5 10.9c.6.5 1 1.2 1 2.1h5c0-.9.4-1.6 1-2.1A6 6 0 0 0 12 3z"/>';
const GAUGE = '<path d="M12 14l4-4"/><path d="M3.5 18a9 9 0 1 1 17 0"/>';
const HA = {
  plugin: icon(HOUSE, false),
  webhook: icon('<circle cx="6" cy="17" r="2.5"/><circle cx="18" cy="17" r="2.5"/><circle cx="12" cy="6" r="2.5"/><path d="M10.7 8.2L7.3 14.8M8.5 17h7M13.3 8.2l3.4 6.6"/>', false),
  service: icon('<path d="M5 12h9M10 7l5 5-5 5"/><path d="M19 5v14"/>', false),
  power: icon(POWER, false), 'power-on': icon(POWER, true),
  dimmer: icon(BULB, false), 'dimmer-on': icon(BULB, true),
  sensor: icon(GAUGE, false), 'sensor-on': icon(GAUGE, true),
};

// Mail & calendar: grey when idle, red with unread mail, yellow shortly before an appointment.
const IDLE = ['#1a1d24', '#c3cad5'];
const ENVELOPE = '<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M3 7l9 6 9-6"/>';
const CALENDAR = '<rect x="3" y="5" width="18" height="16" rx="2"/><path d="M3 10h18M8 3v4M16 3v4"/><path d="M8 14h3v3H8z"/>';
const MAIL = {
  plugin: icon(ENVELOPE, false, IDLE),
  mail: icon(ENVELOPE, false, IDLE), 'mail-on': icon(ENVELOPE, true, ['#3a1012', '#ff6b6b']),
  calendar: icon(CALENDAR, false, IDLE), 'calendar-on': icon(CALENDAR, true),
};

// AudioSwitcher: speaker, lit in AudioSwitcher teal while the profile is active; microphone, red while muted.
const SPEAKER = '<path d="M11 5L6 9H3v6h3l5 4z"/><path d="M15.5 8.5a5 5 0 0 1 0 7M18.5 5.5a9 9 0 0 1 0 13"/>';
const SWAP = '<path d="M4 8h13l-3-3M20 16H7l3 3"/>';
const AUDIO_MIC = '<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5 11a7 7 0 0 0 14 0M12 18v3M9 21h6"/>';
const AUDIO_MIC_OFF = `${AUDIO_MIC}<path d="M4 4l16 16"/>`;
const AUDIO = {
  plugin: icon(SPEAKER, false, IDLE),
  profile: icon(SPEAKER, false, IDLE), 'profile-on': icon(SPEAKER, true, ['#06302c', '#4fe0c8']),
  toggle: icon(SWAP, false, IDLE),
  mic: icon(AUDIO_MIC, false, IDLE), 'mic-off': icon(AUDIO_MIC_OFF, true, ['#3a1012', '#ff6b6b']),
};

// HTTP: globe for the plugin, arrow for a request, refresh for a polled value.
const GLOBE = '<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3a14 14 0 0 1 0 18M12 3a14 14 0 0 0 0 18"/>';
const ARROW = '<path d="M5 12h13M13 6l6 6-6 6"/>';
const REFRESH = '<path d="M20 12a8 8 0 1 1-2.3-5.7"/><path d="M20 4v5h-5"/>';
const HTTP = {
  plugin: icon(GLOBE, false),
  request: icon(ARROW, false),
  poll: icon(REFRESH, false),
};

// Media: disc for the plugin, play/pause (off = play symbol, on = pause symbol), skip arrows, note for now playing.
const DISC = '<circle cx="12" cy="12" r="9"/><circle cx="12" cy="12" r="2.5"/>';
const PLAY = '<path d="M8 5v14l11-7z"/>';
const PAUSE = '<path d="M8 5v14M16 5v14"/>';
const NEXT = '<path d="M5 5v14l9-7zM18 5v14"/>';
const PREV = '<path d="M19 5v14L10 12zM6 5v14"/>';
const NOTE = '<path d="M9 18V5l11-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="17" cy="16" r="3"/>';
const MEDIA = {
  plugin: icon(DISC, false),
  playpause: icon(PLAY, false),
  'playpause-on': icon(PAUSE, true),
  next: icon(NEXT, false),
  previous: icon(PREV, false),
  nowplaying: icon(NOTE, false),
};

// System monitor: pulse line for the plugin, bar chart for the value key.
const PULSE = '<path d="M22 12h-4l-3 9L9 3l-3 9H2"/>';
const BARS = '<path d="M3 3v18h18"/><path d="M7 16v-4M12 16V8M17 16v-6"/>';
const SYSMON = {
  plugin: icon(PULSE, false),
  metric: icon(BARS, false),
};

// Mixer: sliders for the plugin, speaker and window for the app keys (filled = muted).
const SLIDERS = '<path d="M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M1 14h6M9 8h6M17 16h6"/>';
const MUTED_SPEAKER = '<path d="M11 5L6 9H3v6h3l5 4z"/><path d="M16 9l6 6M22 9l-6 6"/>';
const WINDOW = '<rect x="3" y="4" width="18" height="13" rx="2"/><path d="M8 21h8M12 17v4"/>';
const MIXER = {
  plugin: icon(SLIDERS, false),
  app: icon(SPEAKER, false),
  'app-on': icon(MUTED_SPEAKER, true),
  focused: icon(WINDOW, false),
  'focused-on': icon(WINDOW, true),
};

// VoiceMeeter: knob for the plugin, fader for levels, speaker for mute (red when muted), crossed lines for routing, prompt for scripts.
const KNOB = '<circle cx="12" cy="12" r="9"/><path d="M12 12l-3.5-3.5M12 7v1"/>';
const FADER = '<path d="M7 3v18M17 3v18"/><rect x="4" y="13" width="6" height="3" rx="1"/><rect x="14" y="7" width="6" height="3" rx="1"/>';
const ROUTE = '<circle cx="5" cy="6" r="2"/><circle cx="19" cy="18" r="2"/><path d="M7 6h5a5 5 0 0 1 5 5v5"/>';
const PROMPT = '<path d="M4 6l6 6-6 6M12 19h8"/>';
const VOICEMEETER = {
  plugin: icon(KNOB, false, IDLE),
  gain: icon(FADER, false, IDLE), 'gain-on': icon(FADER, true, ['#3a1012', '#ff6b6b']),
  mute: icon(SPEAKER, false, IDLE), 'mute-on': icon(MUTED_SPEAKER, true, ['#3a1012', '#ff6b6b']),
  route: icon(ROUTE, false, IDLE), 'route-on': icon(ROUTE, true, ['#06302c', '#4fe0c8']),
  script: icon(PROMPT, false, IDLE),
};

// Twitch: purple outline icons; the chat mode key fills in while its mode is on.
const TW = ['#1d1630', '#b58cff'];
const TW_ON = ['#4b2a8a', '#ffffff'];
const TV = '<rect x="3" y="4" width="18" height="13" rx="2"/><path d="M9 21h6M12 17v4"/><path d="M10 8v5l4-2.5z"/>';
const FLAG = '<path d="M5 21V4"/><path d="M5 4h11l-2 4 2 4H5"/>';
const SCISSORS = '<circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M8.5 7.5L20 19M8.5 16.5L20 5"/>';
const BUBBLE = '<path d="M21 12a8 8 0 0 1-11.6 7.1L4 20l1.1-4.6A8 8 0 1 1 21 12z"/>';
const EYE = '<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>';
const MEGAPHONE = '<path d="M3 10v4h4l8 4V6L7 10z"/><path d="M19 9a4 4 0 0 1 0 6"/>';
const TWITCH = {
  plugin: icon(TV, false, TW),
  marker: icon(FLAG, false, TW),
  clip: icon(SCISSORS, false, TW),
  chat: icon(BUBBLE, false, TW), 'chat-on': icon(BUBBLE, true, TW_ON),
  viewers: icon(EYE, false, TW),
  ad: icon(MEGAPHONE, false, TW),
};

// YouTube: red outline icons; the status key fills in while a live stream runs.
const YT = ['#2a0d0d', '#ff4e45'];
const YT_ON = ['#c4161c', '#ffffff'];
const YT_PLAY = '<rect x="2" y="5" width="20" height="14" rx="4"/><path d="M10 9v6l5-3z"/>';
const BROADCAST = '<circle cx="12" cy="12" r="2"/><path d="M16.2 7.8a6 6 0 0 1 0 8.4M7.8 16.2a6 6 0 0 1 0-8.4M19.1 4.9a10 10 0 0 1 0 14.2M4.9 19.1a10 10 0 0 1 0-14.2"/>';
const USERS = '<circle cx="9" cy="8" r="3.5"/><path d="M2.5 20a6.5 6.5 0 0 1 13 0"/><path d="M16 4.5a3.5 3.5 0 0 1 0 7M18.5 14.5a6.5 6.5 0 0 1 3 5.5"/>';
const YOUTUBE = {
  plugin: icon(YT_PLAY, false, YT),
  status: icon(BROADCAST, false, YT), 'status-on': icon(BROADCAST, true, YT_ON),
  viewers: icon(USERS, false, YT),
  chat: icon(BUBBLE, false, YT),
};

// Lights: bulb for the plugin, power symbol (filled = on), sun for brightness, thermometer for colour temperature, grid for scenes.
const LAMP = ['#241c08', '#f2b84b'];
const LAMP_ON = ['#5a4306', '#ffe066'];
const SUN = '<circle cx="12" cy="12" r="4"/><path d="M12 2v2M12 20v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M2 12h2M20 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>';
const THERMO = '<path d="M14 4v10.54a4 4 0 1 1-4 0V4a2 2 0 0 1 4 0Z"/>';
const GRID = '<rect x="3" y="3" width="8" height="8" rx="1"/><rect x="13" y="3" width="8" height="8" rx="1"/><rect x="3" y="13" width="8" height="8" rx="1"/><rect x="13" y="13" width="8" height="8" rx="1"/>';
const LIGHTS = {
  plugin: icon(BULB, false, LAMP),
  power: icon(POWER, false, LAMP), 'power-on': icon(POWER, true, LAMP_ON),
  brightness: icon(SUN, false, LAMP), 'brightness-on': icon(SUN, true, LAMP_ON),
  temperature: icon(THERMO, false, LAMP),
  scene: icon(GRID, false, LAMP),
};

// MQTT: radio waves for the plugin, paper plane for publish, power symbol for switches, activity line for values.
const RADIO = '<circle cx="12" cy="12" r="2"/><path d="M16.24 7.76a6 6 0 0 1 0 8.49m-8.48-.01a6 6 0 0 1 0-8.49m11.31-2.82a10 10 0 0 1 0 14.14m-14.14 0a10 10 0 0 1 0-14.14"/>';
const SEND = '<path d="M14.5 21.7a.5.5 0 0 0 .9 0l6.5-19a.5.5 0 0 0-.6-.6l-19 6.5a.5.5 0 0 0 0 .9l7.9 3.2a2 2 0 0 1 1.1 1.1z"/><path d="M21.9 2.1l-10.9 10.9"/>';
const ACTIVITY = '<path d="M22 12h-2.5a2 2 0 0 0-1.9 1.5l-2.4 8.4a.2.2 0 0 1-.5 0L9.2 2.2a.2.2 0 0 0-.5 0l-2.4 8.4A2 2 0 0 1 4.5 12H2"/>';
const MQTT = {
  plugin: icon(RADIO, false),
  publish: icon(SEND, false),
  switch: icon(POWER, false), 'switch-on': icon(POWER, true),
  value: icon(ACTIVITY, false),
};

// Teams: purple line icons; the state image shows the feature in action (muted, camera on, hand up, blur on).
const TEAMS = ['#17142c', '#a9a2ff'];
const TEAMS_ON = ['#3a2e86', '#ffffff'];
const MIC = '<rect x="9" y="2" width="6" height="11" rx="3"/><path d="M19 10v1a7 7 0 0 1-14 0v-1M12 18v4M8 22h8"/>';
const MIC_OFF = '<path d="M1 1l22 22"/><path d="M9 9v3a3 3 0 0 0 5.12 2.12M15 9.34V4a3 3 0 0 0-5.94-.6"/><path d="M17 16.95A7 7 0 0 1 5 12v-2m14 0v2a7 7 0 0 1-.11 1.23M12 19v4M8 23h8"/>';
const CAMERA = '<path d="M23 7l-7 5 7 5V7z"/><rect x="1" y="5" width="15" height="14" rx="2"/>';
const CAMERA_OFF = '<path d="M16 16v1a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h2m5.66 0H14a2 2 0 0 1 2 2v3.34l1 1L23 7v10"/><path d="M1 1l22 22"/>';
const HAND = '<path d="M18 11V6a2 2 0 0 0-4 0v5"/><path d="M14 10V4a2 2 0 0 0-4 0v7"/><path d="M10 10.5V6a2 2 0 0 0-4 0v8"/><path d="M18 8a2 2 0 1 1 4 0v6a8 8 0 0 1-8 8h-2c-2.8 0-4.5-.86-5.99-2.34l-3.6-3.6a2 2 0 0 1 2.83-2.82L7 15"/>';
const BLEND = '<circle cx="9" cy="9" r="7"/><circle cx="15" cy="15" r="7"/>';
const SMILE = '<circle cx="12" cy="12" r="10"/><path d="M8 14s1.5 2 4 2 4-2 4-2"/><path d="M9 9h.01M15 9h.01"/>';
const LOGOUT = '<path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4"/><path d="M16 17l5-5-5-5"/><path d="M21 12H9"/>';
const TEAMS_SET = {
  plugin: icon(USERS, false, TEAMS),
  mute: icon(MIC, false, TEAMS), 'mute-on': icon(MIC_OFF, true, TEAMS_ON),
  video: icon(CAMERA_OFF, false, TEAMS), 'video-on': icon(CAMERA, true, TEAMS_ON),
  hand: icon(HAND, false, TEAMS), 'hand-on': icon(HAND, true, TEAMS_ON),
  blur: icon(BLEND, false, TEAMS), 'blur-on': icon(BLEND, true, TEAMS_ON),
  react: icon(SMILE, false, TEAMS),
  leave: icon(LOGOUT, false, ['#2a0d12', '#ff6b7a']),
};

// Timer: hourglass for countdown (red when it has ended), tomato timer for focus and coffee cup for breaks, stopwatch.
const CLOCK = ['#2a2210', '#f5c451'];
const ALARM = ['#3a1012', '#ff6b6b'];
const TOMATO = ['#3a1412', '#ff7a5c'];
const BREAK = ['#06302c', '#4fe0c8'];
const HOURGLASS = '<path d="M6 2h12M6 22h12M7 2v4a5 5 0 0 0 5 5 5 5 0 0 0 5-5V2M7 22v-4a5 5 0 0 1 5-5 5 5 0 0 1 5 5v4"/>';
const TIMER_DIAL = '<circle cx="12" cy="13" r="8"/><path d="M12 9v4l2.5 2.5M10 2h4M12 2v3"/>';
const COFFEE = '<path d="M17 8h1a4 4 0 0 1 0 8h-1"/><path d="M3 8h14v9a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4z"/><path d="M6 2v2M10 2v2M14 2v2"/>';
const STOPWATCH = '<circle cx="12" cy="13" r="8"/><path d="M12 9v4M10 2h4M12 2v3M18.5 6.5l1.5-1.5"/>';
const TIMER_SET = {
  plugin: icon(HOURGLASS, false, CLOCK),
  countdown: icon(HOURGLASS, false, CLOCK), 'countdown-on': icon(HOURGLASS, true, ALARM),
  pomodoro: icon(TIMER_DIAL, false, TOMATO), 'pomodoro-on': icon(COFFEE, true, BREAK),
  stopwatch: icon(STOPWATCH, false, CLOCK),
};

// GitHub: branch icon for the plugin, check / spinner / cross for the CI state, pull request and bell for the other keys.
const GH = ['#0f1a24', '#8ab4ff'];
const GIT_BRANCH = '<line x1="6" x2="6" y1="3" y2="15"/><circle cx="18" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M18 9a9 9 0 0 1-9 9"/>';
const PULL_REQUEST = '<circle cx="18" cy="18" r="3"/><circle cx="6" cy="6" r="3"/><path d="M13 6h3a2 2 0 0 1 2 2v7"/><line x1="6" x2="6" y1="9" y2="21"/>';
const CHECK_CIRCLE = '<circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/>';
const SPINNER = '<path d="M12 2v4M12 18v4M4.93 4.93l2.83 2.83M16.24 16.24l2.83 2.83M2 12h4M18 12h4M4.93 19.07l2.83-2.83M16.24 7.76l2.83-2.83"/>';
const X_CIRCLE = '<circle cx="12" cy="12" r="10"/><path d="m15 9-6 6M9 9l6 6"/>';
const BELL = '<path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9"/><path d="M10.3 21a1.94 1.94 0 0 0 3.4 0"/>';
const GITHUB = {
  plugin: icon(GIT_BRANCH, false, GH),
  ci: icon(CHECK_CIRCLE, false, ['#0d2a17', '#3fb950']),
  'ci-running': icon(SPINNER, false, ['#2e2508', '#f5c451']),
  'ci-failed': icon(X_CIRCLE, false, ['#3a1012', '#ff6b6b']),
  prs: icon(PULL_REQUEST, false, GH),
  notifications: icon(BELL, false, GH),
  'notifications-on': icon(BELL, true, ['#2e2508', '#f5c451']),
};

// MIDI: piano keys for notes (lit when held or toggled on), dial for controller values, DIN-style plug for program changes.
const MIDI_BLUE = ['#0c1a2e', '#7ab8ff'];
const PIANO = '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M9 4v9M15 4v9M7 13v7M12 13v7M17 13v7"/>';
const MIDI_DIAL = '<circle cx="12" cy="12" r="9"/><path d="M12 12l-3.5-3.5M12 7v1"/>';
const DIN = '<circle cx="12" cy="12" r="9"/><circle cx="8.5" cy="10" r="1"/><circle cx="15.5" cy="10" r="1"/><circle cx="12" cy="15" r="1"/><path d="M9 17.5h6"/>';
const MIDI_SET = {
  plugin: icon(PIANO, false, MIDI_BLUE),
  note: icon(PIANO, false, MIDI_BLUE),
  'note-on': icon(PIANO, true, ['#06302c', '#4fe0c8']),
  cc: icon(MIDI_DIAL, false, MIDI_BLUE),
  'cc-on': icon(MIDI_DIAL, true, ['#06302c', '#4fe0c8']),
  program: icon(DIN, false, MIDI_BLUE),
};

// Spotify: green line icons; lit state uses a filled green and white glyph.
const SPOTIFY = ['#0d1f14', '#1db954'];
const SPOTIFY_ON = ['#0b4d27', '#ffffff'];
const HEART = '<path d="M12 20s-7-4.4-9-9.2C1.6 7.4 3.6 4 7.2 4c2 0 3.6 1.1 4.8 2.8C13.2 5.1 14.8 4 16.8 4 20.4 4 22.4 7.4 21 10.8 19 15.6 12 20 12 20z"/>';
const LIST_PLUS = '<path d="M4 6h11M4 12h11M4 18h7"/><path d="M18 15v6M15 18h6"/>';
const SHUFFLE_ICON = '<path d="M16 3h5v5M4 20L21 3M21 16v5h-5M15 15l6 6M4 4l5 5"/>';
const REPEAT_ICON = '<path d="M17 2l4 4-4 4"/><path d="M3 11v-1a4 4 0 0 1 4-4h14M7 22l-4-4 4-4"/><path d="M21 13v1a4 4 0 0 1-4 4H3"/>';
const REPEAT_ONE = `${REPEAT_ICON}<text x="12" y="15" font-size="8" text-anchor="middle" fill="currentColor" stroke="none">1</text>`;
const SPEAKER_DEVICE = '<rect x="6" y="2" width="12" height="20" rx="2"/><circle cx="12" cy="14" r="3"/><path d="M11 6h2"/>';
const SPOTIFY_SET = {
  plugin: icon(HEART, false, SPOTIFY),
  like: icon(HEART, false, SPOTIFY), 'like-on': icon(HEART, true, SPOTIFY_ON),
  addtoplaylist: icon(LIST_PLUS, false, SPOTIFY),
  shuffle: icon(SHUFFLE_ICON, false, SPOTIFY), 'shuffle-on': icon(SHUFFLE_ICON, true, SPOTIFY_ON),
  repeat: icon(REPEAT_ICON, false, SPOTIFY),
  'repeat-context': icon(REPEAT_ICON, true, SPOTIFY_ON),
  'repeat-track': icon(REPEAT_ONE, true, SPOTIFY_ON),
  device: icon(SPEAKER_DEVICE, false, SPOTIFY),
};

// AudioRouter: blue line icons; play lights green, privacy and record red while active, toggles and sessions fill in.
const AR = ['#0f1d33', '#6aa8ff'];
const AR_ON = ['#1f4fa8', '#ffffff'];
const RED_ON = ['#3a1012', '#ff6b6b'];
const REC_DOT = '<circle cx="12" cy="12" r="8"/><circle cx="12" cy="12" r="3.5" fill="currentColor"/>';
const AUDIOROUTER = {
  plugin: icon(ROUTE, false, AR),
  play: icon(PLAY, false, AR), 'play-on': icon(PLAY, true, ['#06302c', '#4fe0c8']),
  privacy: icon(AUDIO_MIC, false, AR), 'privacy-on': icon(AUDIO_MIC_OFF, true, RED_ON),
  toggle: icon(POWER, false, AR), 'toggle-on': icon(POWER, true, AR_ON),
  level: icon(FADER, false, AR),
  session: icon(GRID, false, AR), 'session-on': icon(GRID, true, AR_ON),
  record: icon(REC_DOT, false, AR), 'record-on': icon(REC_DOT, true, RED_ON),
  sound: icon(NOTE, false, AR),
};

// Headset: headphones in HeadsetTray green; mic red while muted, battery red when low.
const HS = ['#0d2418', '#5fd38a'];
const HS_ON = ['#1f7a45', '#ffffff'];
const HEADPHONES = '<path d="M4 15v-3a8 8 0 0 1 16 0v3"/><rect x="3" y="14" width="4" height="6" rx="1.5"/><rect x="17" y="14" width="4" height="6" rx="1.5"/>';
const WAVES = '<path d="M3 12c2-3 4-3 6 0s4 3 6 0 4-3 6 0"/><path d="M3 17c2-3 4-3 6 0s4 3 6 0 4-3 6 0" opacity=".5"/><path d="M3 7c2-3 4-3 6 0s4 3 6 0 4-3 6 0" opacity=".5"/>';
const BALANCE = '<path d="M4 8h16M4 16h16"/><circle cx="9" cy="8" r="2.5" fill="currentColor"/><circle cx="15" cy="16" r="2.5" fill="currentColor"/>';
const EQ_BARS = '<path d="M5 20v-6M5 10V4M12 20v-9M12 7V4M19 20v-4M19 12V4"/><path d="M3 14h4M10 7h4M17 16h4"/>';
const BATTERY = '<rect x="3" y="7" width="16" height="10" rx="2"/><path d="M21 11v2"/><path d="M6 10v4M9 10v4"/>';
const HEADSET = {
  plugin: icon(HEADPHONES, false, HS),
  mic: icon(AUDIO_MIC, false, HS), 'mic-off': icon(AUDIO_MIC_OFF, true, RED_ON),
  noise: icon(WAVES, false, HS), 'noise-on': icon(WAVES, true, HS_ON),
  level: icon(BALANCE, false, HS),
  eq: icon(EQ_BARS, false, HS), 'eq-on': icon(EQ_BARS, true, HS_ON),
  battery: icon(BATTERY, false, HS), 'battery-low': icon(BATTERY, true, RED_ON),
};

(async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 144, height: 144 } });
  for (const [dir, set] of [['plugins/obs/de.opendeckn3.obs.sdPlugin/imgs', OBS], ['plugins/homeassistant/de.opendeckn3.homeassistant.sdPlugin/imgs', HA],
    ['plugins/mailcalendar/de.opendeckn3.mailcalendar.sdPlugin/imgs', MAIL],
    ['plugins/audioswitcher/de.opendeckn3.audioswitcher.sdPlugin/imgs', AUDIO],
    ['plugins/http/de.opendeckn3.http.sdPlugin/imgs', HTTP],
    ['plugins/media/de.opendeckn3.media.sdPlugin/imgs', MEDIA],
    ['plugins/sysmon/de.opendeckn3.sysmon.sdPlugin/imgs', SYSMON],
    ['plugins/mixer/de.opendeckn3.mixer.sdPlugin/imgs', MIXER],
    ['plugins/voicemeeter/de.opendeckn3.voicemeeter.sdPlugin/imgs', VOICEMEETER],
    ['plugins/twitch/de.opendeckn3.twitch.sdPlugin/imgs', TWITCH],
    ['plugins/youtube/de.opendeckn3.youtube.sdPlugin/imgs', YOUTUBE],
    ['plugins/lights/de.opendeckn3.lights.sdPlugin/imgs', LIGHTS],
    ['plugins/mqtt/de.opendeckn3.mqtt.sdPlugin/imgs', MQTT],
    ['plugins/teams/de.opendeckn3.teams.sdPlugin/imgs', TEAMS_SET],
    ['plugins/timer/de.opendeckn3.timer.sdPlugin/imgs', TIMER_SET],
    ['plugins/github/de.opendeckn3.github.sdPlugin/imgs', GITHUB],
    ['plugins/midi/de.opendeckn3.midi.sdPlugin/imgs', MIDI_SET],
    ['plugins/spotify/de.opendeckn3.spotify.sdPlugin/imgs', SPOTIFY_SET],
    ['plugins/audiorouter/de.opendeckn3.audiorouter.sdPlugin/imgs', AUDIOROUTER],
    ['plugins/headset/de.opendeckn3.headset.sdPlugin/imgs', HEADSET]]) {
    const out = path.resolve(__dirname, '..', dir);
    fs.mkdirSync(out, { recursive: true });
    for (const [name, html] of Object.entries(set)) {
      await page.setContent(`<body style="margin:0">${html}</body>`);
      await page.screenshot({ path: path.join(out, `${name}.png`) });
    }
    console.log('written', Object.keys(set).length, 'icons to', dir);
  }
  await browser.close();
})().catch((e) => { console.error(e); process.exit(1); });
