import type { ShortcutMeta } from './catalog';

export interface MacosPermissionsStatus {
  screenRecording: boolean;
  accessibility: boolean;
  microphone: 'granted' | 'denied' | 'not_determined' | string;
}

export interface OsLabels {
  os: string;
  isMac: boolean;
  osBadge: string;
  credStore: string;
  ocrEngineName: string;
  pasteShortcut: string;
  snapKey: string;
  snipKey: string;
  hideKey: string;
  clickThroughKey: string;
  micKey: string;
  chatKey: string;
  settingsKey: string;
  panicKey: string;
}

export function getOsLabels(os?: string | null): OsLabels {
  const normalized = (os ?? 'windows').toLowerCase();
  const isMac = normalized === 'macos' || normalized === 'darwin';
  if (isMac) {
    return {
      os: 'macos',
      isMac: true,
      osBadge: 'macOS',
      credStore: 'macOS Keychain',
      ocrEngineName: 'Apple Vision OCR',
      pasteShortcut: 'Cmd+V',
      snapKey: 'Ctrl+Shift+S',
      snipKey: 'Ctrl+Shift+A',
      hideKey: 'Ctrl+Shift+V',
      clickThroughKey: 'Ctrl+Option+A',
      micKey: 'Ctrl+Option+R',
      chatKey: 'Ctrl+Shift+C',
      settingsKey: 'Ctrl+,',
      panicKey: 'Ctrl+Option+Q',
    };
  }

  return {
    os: 'windows',
    isMac: false,
    osBadge: 'Windows x64',
    credStore: 'Windows Credential Manager',
    ocrEngineName: 'Windows OCR',
    pasteShortcut: 'Ctrl+V',
    snapKey: 'Ctrl+Shift+S',
    snipKey: 'Ctrl+Shift+A',
    hideKey: 'Ctrl+Shift+V',
    clickThroughKey: 'Alt+A',
    micKey: 'Alt+R',
    chatKey: 'Ctrl+Shift+C',
    settingsKey: 'Ctrl+,',
    panicKey: 'Ctrl+Alt+Q',
  };
}

export function getGlobalShortcutsForOs(os?: string | null): readonly ShortcutMeta[] {
  const labels = getOsLabels(os);
  return [
    { keys: labels.snapKey, action: 'Snap full screen & solve' },
    { keys: labels.snipKey, action: 'Snip screen area & solve' },
    { keys: labels.hideKey, action: 'Hide / show OpenCluely' },
    { keys: labels.clickThroughKey, action: 'Click through overlay toggle' },
    { keys: labels.micKey, action: 'Start / stop voice listening' },
    { keys: labels.chatKey, action: 'Open Answer & Chat box' },
    { keys: labels.settingsKey, action: 'Open / close Settings' },
    { keys: labels.panicKey, action: 'Hide everything & clear session' },
    { keys: 'Esc', action: 'Stop auto-typing or cancel snip' },
  ];
}
