import type { BezelGlowMode, BloomAlgorithm, CRTColorMode, CRTMaskType, CRTSettings, CursorStyle } from 'scanline-virtual-screen/core';
import { getCustomColorProfiles, isColorProfile, replaceCustomColorProfiles, type TerminalColorProfile } from 'scanline-virtual-screen/core';
export { DEFAULT_CRT_SETTINGS } from 'scanline-virtual-screen/core';
import { DEFAULT_CRT_SETTINGS, defaultScreenProfile, legacyPresetFromProfile, normalizeProfile } from 'scanline-virtual-screen/core';

export const RESOLUTIONS = [
  { id: 'physical', label: 'Physical Window — fill available space' },
  { id: 'physical-4x3', label: 'Physical 4:3 — window pixels', width: 4, height: 3 },
  { id: 'physical-3x4', label: 'Physical 3:4 — window pixels', width: 3, height: 4 },
  { id: 'physical-8x5', label: 'Physical 8:5 — window pixels', width: 8, height: 5 },
  { id: '420x300', label: 'VGA-X — 420×300 (14:10)', width: 420, height: 300 },
  { id: '640x480', label: 'VGA — 640×480 (4:3)', width: 640, height: 480 },
  { id: '800x600', label: 'SVGA — 800×600 (4:3)', width: 800, height: 600 },
  { id: '1024x768', label: 'XGA — 1024×768 (4:3)', width: 1024, height: 768 },
  { id: '1280x800', label: '1280×800 (16:10)', width: 1280, height: 800 },
] as const;

export type ResolutionId = (typeof RESOLUTIONS)[number]['id'];
export const BROWSER_FORM_FACTORS = [
  { id: 'physical', label: 'Physical windows' },
  { id: '4:3', label: '4:3', width: 4, height: 3 },
  { id: '8:5', label: '8:5', width: 8, height: 5 },
] as const;

export type BrowserFormFactorId = (typeof BROWSER_FORM_FACTORS)[number]['id'];
export type TabPlacement = 'top' | 'left';

export const DEFAULT_RESOLUTION: ResolutionId = '1024x768';
export const DEFAULT_BROWSER_FORM_FACTOR: BrowserFormFactorId = 'physical';

let paletteCatalogVersion = 0;
let paletteCatalogReady = false;
const warnedMissingPalettes = new Set<string>();

export function replaceLuaColorProfiles(profiles: readonly TerminalColorProfile[]): boolean {
  paletteCatalogReady = true;
  if (JSON.stringify(getCustomColorProfiles()) === JSON.stringify(profiles)) return false;
  replaceCustomColorProfiles(profiles);
  paletteCatalogVersion += 1;
  return true;
}

export function markLuaColorProfilesReady(): void { paletteCatalogReady = true; }

export function warnIfMissingColorProfile(id: string, onWarning: (message: string) => void): void {
  if (!paletteCatalogReady || !id.startsWith('lua:') || getCustomColorProfiles().some((profile) => profile.id === id)) return;
  const key = `${paletteCatalogVersion}:${id}`;
  if (warnedMissingPalettes.has(key)) return;
  warnedMissingPalettes.add(key);
  onWarning(`Color palette ${id} is unavailable; using the default palette.`);
}

export type AppSettings = {
  version: 1;
  browserFormFactor: BrowserFormFactorId;
  tabPlacement: TabPlacement;
  hideTabsBar: boolean;
  hideTabsBarOnlyIfSingleTab: boolean;
  globalHotkeyEnabled: boolean;
  slideFromTop: boolean;
  autoUpdateEnabled: boolean;
  settingsScale: number;
  galleryCardSize: number;
  showSettingsPanel: boolean;
  showAiPanel: boolean;
  aiAssistantDisabled: boolean;
  lastAiSelection?: { model: string; effort: string };
  mcpEnabled: boolean;
  mcpKeepTabsOpen: boolean;
  defaultShell: string;
  explorerIntegrationEnabled: boolean;
  smoothScrollback: boolean;
  smoothTuiScrolling: boolean;
  rmbMenuInTerm: boolean;
  channelSwitchEffect: boolean;
};

export type StoredSettings = AppSettings & {
  resolution: ResolutionId;
  crt: CRTSettings;
};

export function appGlobalsFromStored(stored: StoredSettings): Omit<AppSettings, 'version'> {
  return {
    browserFormFactor: stored.browserFormFactor, tabPlacement: stored.tabPlacement, hideTabsBar: stored.hideTabsBar,
    hideTabsBarOnlyIfSingleTab: stored.hideTabsBarOnlyIfSingleTab, globalHotkeyEnabled: stored.globalHotkeyEnabled,
    slideFromTop: stored.slideFromTop, autoUpdateEnabled: stored.autoUpdateEnabled, settingsScale: stored.settingsScale,
    galleryCardSize: stored.galleryCardSize,
    showSettingsPanel: stored.showSettingsPanel, showAiPanel: stored.showAiPanel, aiAssistantDisabled: stored.aiAssistantDisabled,
    lastAiSelection: stored.lastAiSelection, mcpEnabled: stored.mcpEnabled, mcpKeepTabsOpen: stored.mcpKeepTabsOpen,
    defaultShell: stored.defaultShell, explorerIntegrationEnabled: stored.explorerIntegrationEnabled,
    smoothScrollback: stored.smoothScrollback, smoothTuiScrolling: stored.smoothTuiScrolling,
    rmbMenuInTerm: stored.rmbMenuInTerm, channelSwitchEffect: stored.channelSwitchEffect,
  };
}

export function mergeAppGlobals(stored: StoredSettings, globals: Omit<AppSettings, 'version'>): StoredSettings {
  return { ...stored, ...globals };
}

export type PresetSettings = {
  version: 1;
  resolution: ResolutionId;
  crt: CRTSettings;
};

export type TabPresetState = {
  name: string;
  draftName: string;
  settings: PresetSettings;
  dirty: boolean;
};

export const shouldHideTabsBar = (hide: boolean, onlyIfSingleTab: boolean, tabCount: number): boolean =>
  hide && (!onlyIfSingleTab || tabCount <= 1);

const numericRanges = {
  consoleFontSize: [6, 32],
  cellWidthAdjustment: [-8, 16],
  cellHeightAdjustment: [-8, 16],
  curvature: [0, 0.5],
  scanlineCount: [0, 768],
  scanlineIntensity: [0, 1],
  aberration: [0, 5],
  aberrationFalloff: [1, 4],
  vignette: [0, 1],
  phosphor: [0, 1],
  bloom: [0, 1],
  glow: [0, 2],
  glowRadius: [1, 6],
  persistence: [0, 1],
  persistenceEnergy: [0, 0.5],
  persistenceIntensity: [0, 4],
  imageBrightness: [0.5, 1.5],
  imageContrast: [0.5, 1.5],
  backgroundDesaturation: [0, 1],
  beamModulation: [0, 1],
  breathing: [0, 1],
  ambientGlassLight: [0, 1],
  bezelHighlight: [0, 1],
  bezelThickness: [0, 10],
  reflexBar: [0, 1],
  reflexBarPosY: [0, 0.5],
  reflexBarWidth: [0.95, 1],
  reflexBarHeight: [0.05, 0.6],
  imperfectSignal: [0, 1],
  humBar: [0, 1],
  maskStrength: [0, 1],
  cursorBrightness: [0, 1],
} as const;

const isResolution = (value: unknown): value is ResolutionId =>
  RESOLUTIONS.some((resolution) => resolution.id === value);

const isColorMode = (value: unknown): value is CRTColorMode =>
  value === 'color' || value === 'bw' || value === 'green' || value === 'green-p39' || value === 'amber' || value === 'blue';
const isMaskType = (value: unknown): value is CRTMaskType =>
  value === 'off' || value === 'aperture' || value === 'slot' || value === 'shadow';

const isBloomAlgorithm = (value: unknown): value is BloomAlgorithm => value === 'soft' || value === 'spiral';
const isBezelGlowMode = (value: unknown): value is BezelGlowMode => value === 'spill' || value === 'reflection';

const isCursorStyle = (value: unknown): value is CursorStyle =>
  value === 'block' || value === 'underline' || value === 'bar';

const numberInRange = (value: unknown, min: number, max: number): value is number =>
  typeof value === 'number' && Number.isFinite(value) && value >= min && value <= max;

const integerInRange = (value: unknown, min: number, max: number): value is number =>
  Number.isInteger(value) && numberInRange(value, min, max);

export function loadStoredSettings(raw: string | null): StoredSettings {
  const result: StoredSettings = {
    version: 1,
    browserFormFactor: DEFAULT_BROWSER_FORM_FACTOR,
    resolution: DEFAULT_RESOLUTION,
    tabPlacement: 'top',
    hideTabsBar: false,
    hideTabsBarOnlyIfSingleTab: true,
    globalHotkeyEnabled: true,
    slideFromTop: true,
    autoUpdateEnabled: true,
    settingsScale: 0.9,
    galleryCardSize: 100,
    showSettingsPanel: false,
    showAiPanel: false,
    aiAssistantDisabled: false,
    mcpEnabled: false,
    mcpKeepTabsOpen: false,
    defaultShell: '',
    explorerIntegrationEnabled: false,
    smoothScrollback: true,
    smoothTuiScrolling: true,
    rmbMenuInTerm: true,
    channelSwitchEffect: DEFAULT_CRT_SETTINGS.channelSwitchEffect,
    crt: { ...DEFAULT_CRT_SETTINGS },
  };
  if (!raw) return result;

  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object') return result;
    const value = parsed as {
      resolution?: unknown;
      browserFormFactor?: unknown;
      tabPlacement?: unknown;
      hideTabsBar?: unknown;
      hideTabsBarOnlyIfSingleTab?: unknown;
      hideTabsWhenSingleSession?: unknown;
      globalHotkeyEnabled?: unknown;
      slideFromTop?: unknown;
      autoUpdateEnabled?: unknown;
      settingsScale?: unknown;
      galleryCardSize?: unknown;
      showSettingsPanel?: unknown;
      showAiPanel?: unknown;
      aiAssistantDisabled?: unknown;
      lastAiSelection?: unknown;
      mcpEnabled?: unknown;
      mcpKeepTabsOpen?: unknown;
      defaultShell?: unknown;
      explorerIntegrationEnabled?: unknown;
      smoothScrollback?: unknown;
      smoothTuiScrolling?: unknown;
      rmbMenuInTerm?: unknown;
      channelSwitchEffect?: unknown;
      crt?: Record<string, unknown>;
    };
    if (isResolution(value.resolution)) result.resolution = value.resolution;
    if (BROWSER_FORM_FACTORS.some((factor) => factor.id === value.browserFormFactor)) result.browserFormFactor = value.browserFormFactor as BrowserFormFactorId;
    if (value.tabPlacement === 'top' || value.tabPlacement === 'left') result.tabPlacement = value.tabPlacement;
    if (typeof value.hideTabsBar === 'boolean') result.hideTabsBar = value.hideTabsBar;
    else if (typeof value.hideTabsWhenSingleSession === 'boolean') result.hideTabsBar = value.hideTabsWhenSingleSession;
    if (typeof value.hideTabsBarOnlyIfSingleTab === 'boolean') result.hideTabsBarOnlyIfSingleTab = value.hideTabsBarOnlyIfSingleTab;
    if (typeof value.globalHotkeyEnabled === 'boolean') result.globalHotkeyEnabled = value.globalHotkeyEnabled;
    if (typeof value.slideFromTop === 'boolean') result.slideFromTop = value.slideFromTop;
    if (typeof value.autoUpdateEnabled === 'boolean') result.autoUpdateEnabled = value.autoUpdateEnabled;
    if (numberInRange(value.settingsScale, 0.75, 1.5)) result.settingsScale = value.settingsScale;
    if (integerInRange(value.galleryCardSize, 80, 200)) result.galleryCardSize = value.galleryCardSize;
    if (typeof value.showSettingsPanel === 'boolean') result.showSettingsPanel = value.showSettingsPanel;
    if (typeof value.showAiPanel === 'boolean') result.showAiPanel = value.showAiPanel;
    if (typeof value.aiAssistantDisabled === 'boolean') result.aiAssistantDisabled = value.aiAssistantDisabled;
    if (value.lastAiSelection && typeof value.lastAiSelection === 'object') {
      const selection = value.lastAiSelection as { model?: unknown; effort?: unknown };
      if (typeof selection.model === 'string' && selection.model.length > 0 && selection.model.length <= 128 && typeof selection.effort === 'string' && selection.effort.length > 0 && selection.effort.length <= 64) {
        result.lastAiSelection = { model: selection.model, effort: selection.effort };
      }
    }
    if (typeof value.mcpEnabled === 'boolean') result.mcpEnabled = value.mcpEnabled;
    if (typeof value.mcpKeepTabsOpen === 'boolean') result.mcpKeepTabsOpen = value.mcpKeepTabsOpen;
    if (typeof value.defaultShell === 'string' && value.defaultShell.length <= 1024) result.defaultShell = value.defaultShell;
    if (typeof value.explorerIntegrationEnabled === 'boolean') result.explorerIntegrationEnabled = value.explorerIntegrationEnabled;
    if (typeof value.smoothScrollback === 'boolean') result.smoothScrollback = value.smoothScrollback;
    if (typeof value.smoothTuiScrolling === 'boolean') result.smoothTuiScrolling = value.smoothTuiScrolling;
    if (typeof value.rmbMenuInTerm === 'boolean') result.rmbMenuInTerm = value.rmbMenuInTerm;
    if (typeof value.channelSwitchEffect === 'boolean') result.channelSwitchEffect = value.channelSwitchEffect;
    else if (typeof value.crt?.channelSwitchEffect === 'boolean') result.channelSwitchEffect = value.crt.channelSwitchEffect;
    if (!value.crt || typeof value.crt !== 'object') return result;

    for (const [key, range] of Object.entries(numericRanges)) {
      const candidate = value.crt[key];
      const valid = key === 'cellWidthAdjustment' || key === 'cellHeightAdjustment'
        ? integerInRange(candidate, range[0], range[1])
        : numberInRange(candidate, range[0], range[1]);
      if (valid) {
        result.crt[key as keyof typeof numericRanges] = candidate as never;
      }
    }
    if (typeof value.crt.bezelGlow === 'boolean') result.crt.bezelGlow = value.crt.bezelGlow;
    if (isBezelGlowMode(value.crt.bezelGlowMode)) result.crt.bezelGlowMode = value.crt.bezelGlowMode;
    if (typeof value.crt.showBezel === 'boolean') result.crt.showBezel = value.crt.showBezel;
    if (typeof value.crt.crtEmulation === 'boolean') result.crt.crtEmulation = value.crt.crtEmulation;
    if (typeof value.crt.channelSwitchEffect === 'boolean') result.crt.channelSwitchEffect = value.crt.channelSwitchEffect;
    if (typeof value.crt.reflexBarEnabled === 'boolean') result.crt.reflexBarEnabled = value.crt.reflexBarEnabled;
    if (value.crt.colorProfile === 'zx-spectrum' || value.crt.colorProfile === 'retrowave') result.crt.colorProfile = 'cyberpunk';
    else if (value.crt.colorProfile === 'circadia') result.crt.colorProfile = 'chalkbox' as CRTSettings['colorProfile'];
    else if (isColorProfile(value.crt.colorProfile)) result.crt.colorProfile = value.crt.colorProfile;
    if (typeof value.crt.consoleFont === 'string' && value.crt.consoleFont.length > 0 && value.crt.consoleFont.length <= 128) {
      result.crt.consoleFont = value.crt.consoleFont;
    }
    const rawFallback = value.crt.fallbackFont ?? value.crt.FallbackFont ?? (value as { fallbackFont?: unknown; FallbackFont?: unknown }).fallbackFont ?? (value as { fallbackFont?: unknown; FallbackFont?: unknown }).FallbackFont;
    if (typeof rawFallback === 'string') {
      const trimmed = rawFallback.trim();
      if (trimmed.length > 0 && trimmed.length <= 128) {
        result.crt.fallbackFont = trimmed;
      }
    }
    if (typeof value.crt.antiAliasedPixels === 'boolean') {
      result.crt.antiAliasedPixels = value.crt.antiAliasedPixels;
    }
    if (isColorMode(value.crt.colorMode)) result.crt.colorMode = value.crt.colorMode;
    if (isMaskType(value.crt.maskType)) result.crt.maskType = value.crt.maskType;
    if (isBloomAlgorithm(value.crt.bloomAlgorithm)) result.crt.bloomAlgorithm = value.crt.bloomAlgorithm;
    if (isCursorStyle(value.crt.cursorStyle)) result.crt.cursorStyle = value.crt.cursorStyle;
    if (typeof value.crt.cursorBlink === 'boolean') result.crt.cursorBlink = value.crt.cursorBlink;
    if (typeof value.crt.seamlessPseudographics === 'boolean') result.crt.seamlessPseudographics = value.crt.seamlessPseudographics;
  } catch {
    // Corrupt localStorage must never prevent the demo from starting.
  }
  return result;
}

export const DEFAULT_PRESET_SETTINGS: Readonly<PresetSettings> = Object.freeze({
  version: 1,
  resolution: DEFAULT_RESOLUTION,
  crt: { ...DEFAULT_CRT_SETTINGS, seamlessPseudographics: true },
});

export function clonePresetSettings(preset: PresetSettings): PresetSettings {
  return { version: 1, resolution: preset.resolution, crt: { ...preset.crt, seamlessPseudographics: preset.crt.seamlessPseudographics ?? true } };
}

export function presetFromStored(stored: StoredSettings): PresetSettings {
  return clonePresetSettings({ version: 1, resolution: stored.resolution, crt: stored.crt });
}

export function equalPresetSettings(left: PresetSettings, right: PresetSettings): boolean {
  return left.resolution === right.resolution && JSON.stringify(left.crt) === JSON.stringify(right.crt);
}

export function loadPresetSettings(raw: string): PresetSettings | null {
  try {
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object') return null;
    const value = parsed as { version?: unknown; resolution?: unknown; crt?: unknown };
    if ((parsed as { schemaVersion?: unknown }).schemaVersion === 1) {
      const normalized = normalizeProfile(parsed, defaultScreenProfile(DEFAULT_RESOLUTION), RESOLUTIONS);
      return normalized ? legacyPresetFromProfile(normalized) as PresetSettings : null;
    }
    if (value.version !== 1 || !isResolution(value.resolution) || !value.crt || typeof value.crt !== 'object' || Array.isArray(value.crt)) return null;
    const stored = loadStoredSettings(JSON.stringify({ ...value, resolution: value.resolution, crt: value.crt }));
    return presetFromStored(stored);
  } catch {
    return null;
  }
}
