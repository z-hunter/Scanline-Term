import { describe, expect, it, vi } from 'vitest';
import { colorProfile, profileFromLegacyPreset } from 'scanline-virtual-screen/core';
import { clonePresetSettings, DEFAULT_BROWSER_FORM_FACTOR, DEFAULT_CRT_SETTINGS, DEFAULT_PRESET_SETTINGS, DEFAULT_RESOLUTION, equalPresetSettings, loadPresetSettings, loadStoredSettings, replaceLuaColorProfiles, shouldHideTabsBar, warnIfMissingColorProfile } from './settings';

describe('CRT settings', () => {
  it('defaults gallery card size to 100% and accepts only integer percentages from 80 to 200', () => {
    expect(loadStoredSettings(null).galleryCardSize).toBe(100);
    expect(loadStoredSettings(JSON.stringify({ galleryCardSize: 200 })).galleryCardSize).toBe(200);
    for (const galleryCardSize of [79, 201, 100.5, '120']) {
      expect(loadStoredSettings(JSON.stringify({ galleryCardSize })).galleryCardSize).toBe(100);
    }
  });
  it('rejects corrupt values and falls back to VGA', () => {
    const loaded = loadStoredSettings(
      JSON.stringify({ resolution: 'not-a-resolution', crt: { bloom: 9, persistenceIntensity: 0.35, curvature: 0.25, colorMode: 'invalid', imageBrightness: 9 } }),
    );
    expect(loaded.resolution).toBe(DEFAULT_RESOLUTION);
    expect(loaded.crt.bloom).toBe(DEFAULT_CRT_SETTINGS.bloom);
    expect(loaded.crt.persistenceIntensity).toBe(0.35);
    expect(loaded.crt.curvature).toBe(0.25);
    expect(loaded.crt.colorMode).toBe(DEFAULT_CRT_SETTINGS.colorMode);
    expect(loaded.crt.imageBrightness).toBe(DEFAULT_CRT_SETTINGS.imageBrightness);
  });

  it('accepts the physical display resolution', () => {
    expect(loadStoredSettings(JSON.stringify({ resolution: 'physical' })).resolution).toBe('physical');
    expect(loadStoredSettings(JSON.stringify({ resolution: 'physical-4x3' })).resolution).toBe('physical-4x3');
    expect(loadStoredSettings(JSON.stringify({ resolution: 'physical-8x5' })).resolution).toBe('physical-8x5');
  });

  it('defaults tab placement to top and accepts only supported placements', () => {
    expect(loadStoredSettings(null).tabPlacement).toBe('top');
    expect(loadStoredSettings(JSON.stringify({ tabPlacement: 'left' })).tabPlacement).toBe('left');
    expect(loadStoredSettings(JSON.stringify({ tabPlacement: 'bottom' })).tabPlacement).toBe('top');
  });

  it('defaults, validates, and migrates tab bar visibility', () => {
    const initial = loadStoredSettings(null);
    expect(initial.hideTabsBar).toBe(false);
    expect(initial.hideTabsBarOnlyIfSingleTab).toBe(true);
    expect(loadStoredSettings(JSON.stringify({ hideTabsBar: true, hideTabsBarOnlyIfSingleTab: false }))).toMatchObject({ hideTabsBar: true, hideTabsBarOnlyIfSingleTab: false });
    expect(loadStoredSettings(JSON.stringify({ hideTabsWhenSingleSession: true }))).toMatchObject({ hideTabsBar: true, hideTabsBarOnlyIfSingleTab: true });
    expect(loadStoredSettings(JSON.stringify({ hideTabsBar: 'yes', hideTabsBarOnlyIfSingleTab: 'no' }))).toMatchObject({ hideTabsBar: false, hideTabsBarOnlyIfSingleTab: true });
  });

  it('defaults and validates browser form factors', () => {
    expect(loadStoredSettings(null).browserFormFactor).toBe(DEFAULT_BROWSER_FORM_FACTOR);
    expect(loadStoredSettings(JSON.stringify({ browserFormFactor: '4:3' })).browserFormFactor).toBe('4:3');
    expect(loadStoredSettings(JSON.stringify({ browserFormFactor: '8:5' })).browserFormFactor).toBe('8:5');
    expect(loadStoredSettings(JSON.stringify({ browserFormFactor: '16:10' })).browserFormFactor).toBe(DEFAULT_BROWSER_FORM_FACTOR);
  });

  it('hides the whole tab bar always or only for a single tab', () => {
    expect(shouldHideTabsBar(false, false, 2)).toBe(false);
    expect(shouldHideTabsBar(true, false, 2)).toBe(true);
    expect(shouldHideTabsBar(true, true, 1)).toBe(true);
    expect(shouldHideTabsBar(true, true, 2)).toBe(false);
  });

  it('defaults and validates the global hotkey switch', () => {
    expect(loadStoredSettings(null).globalHotkeyEnabled).toBe(true);
    expect(loadStoredSettings(JSON.stringify({ globalHotkeyEnabled: false })).globalHotkeyEnabled).toBe(false);
    expect(loadStoredSettings(JSON.stringify({ globalHotkeyEnabled: 'yes' })).globalHotkeyEnabled).toBe(true);
  });

  it('defaults and validates the summon slide switch', () => {
    expect(loadStoredSettings(null).slideFromTop).toBe(true);
    expect(loadStoredSettings(JSON.stringify({ slideFromTop: false })).slideFromTop).toBe(false);
    expect(loadStoredSettings(JSON.stringify({ slideFromTop: 'yes' })).slideFromTop).toBe(true);
  });

  it('preserves the selected default shell', () => {
    expect(loadStoredSettings(null).defaultShell).toBe('');
    expect(loadStoredSettings(JSON.stringify({ defaultShell: 'C:\\Program Files\\PowerShell\\7\\pwsh.exe' })).defaultShell).toContain('pwsh.exe');
    expect(loadStoredSettings(JSON.stringify({ defaultShell: 7 })).defaultShell).toBe('');
  });

  it('defaults and validates settings and AI panel visibility', () => {
    const initial = loadStoredSettings(null);
    expect(initial.showSettingsPanel).toBe(false);
    expect(initial.showAiPanel).toBe(false);
    expect(initial.aiAssistantDisabled).toBe(false);
    expect(initial.autoUpdateEnabled).toBe(true);

    const loaded = loadStoredSettings(
      JSON.stringify({ showSettingsPanel: true, showAiPanel: true, aiAssistantDisabled: true, autoUpdateEnabled: false }),
    );
    expect(loaded.showSettingsPanel).toBe(true);
    expect(loaded.showAiPanel).toBe(true);
    expect(loaded.aiAssistantDisabled).toBe(true);
    expect(loaded.autoUpdateEnabled).toBe(false);

    const invalid = loadStoredSettings(
      JSON.stringify({ showSettingsPanel: 'open', showAiPanel: 1, aiAssistantDisabled: 'yes', autoUpdateEnabled: 'yes' }),
    );
    expect(invalid.showSettingsPanel).toBe(false);
    expect(invalid.showAiPanel).toBe(false);
    expect(invalid.aiAssistantDisabled).toBe(false);
    expect(invalid.autoUpdateEnabled).toBe(true);
    expect(loadStoredSettings(JSON.stringify({ crt: { colorProfile: 'circadia' } })).crt.colorProfile).toBe('chalkbox');
  });

  it('defaults and validates smooth scrollback', () => {
    expect(loadStoredSettings(null).smoothScrollback).toBe(true);
    expect(loadStoredSettings(JSON.stringify({ smoothScrollback: true })).smoothScrollback).toBe(true);
    expect(loadStoredSettings(JSON.stringify({ smoothScrollback: 'yes' })).smoothScrollback).toBe(true);
    expect(loadStoredSettings(null).smoothTuiScrolling).toBe(true);
    expect(loadStoredSettings(JSON.stringify({ smoothTuiScrolling: false })).smoothTuiScrolling).toBe(false);
    expect(loadStoredSettings(JSON.stringify({ smoothTuiScrolling: 'no' })).smoothTuiScrolling).toBe(true);
  });

  it('defaults and validates the terminal RMB menu switch', () => {
    expect(loadStoredSettings(null).rmbMenuInTerm).toBe(true);
    expect(loadStoredSettings(JSON.stringify({ rmbMenuInTerm: false })).rmbMenuInTerm).toBe(false);
    expect(loadStoredSettings(JSON.stringify({ rmbMenuInTerm: 'yes' })).rmbMenuInTerm).toBe(true);
  });

  it('accepts virtual screens in all supported aspect ratios', () => {
    expect(loadStoredSettings(JSON.stringify({ resolution: '640x480' })).resolution).toBe('640x480');
    expect(loadStoredSettings(JSON.stringify({ resolution: '1280x800' })).resolution).toBe('1280x800');
  });

  it('survives malformed JSON', () => {
    expect(loadStoredSettings('{broken').crt).toEqual(DEFAULT_CRT_SETTINGS);
  });

  it('accepts the expanded trail intensity range', () => {
    const loaded = loadStoredSettings(JSON.stringify({ crt: { persistenceIntensity: 2 } }));
    expect(loaded.crt.persistenceIntensity).toBe(2);
  });

  it('accepts only safe afterglow energy values', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { persistenceEnergy: 0.25 } })).crt.persistenceEnergy).toBe(0.25);
    expect(loadStoredSettings(JSON.stringify({ crt: { persistenceEnergy: 0.6 } })).crt.persistenceEnergy).toBe(0.09);
  });

  it('accepts the expanded glow intensity range', () => {
    const loaded = loadStoredSettings(JSON.stringify({ crt: { glow: 2 } }));
    expect(loaded.crt.glow).toBe(2);
  });

  it('accepts only safe glow radius values', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { glowRadius: 6 } })).crt.glowRadius).toBe(6);
    expect(loadStoredSettings(JSON.stringify({ crt: { glowRadius: 7 } })).crt.glowRadius).toBe(3);
  });

  it('validates edge misconvergence falloff', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { aberrationFalloff: 1 } })).crt.aberrationFalloff).toBe(1);
    expect(loadStoredSettings(JSON.stringify({ crt: { aberrationFalloff: 4 } })).crt.aberrationFalloff).toBe(4);
    expect(loadStoredSettings(JSON.stringify({ crt: { aberrationFalloff: 0.5 } })).crt.aberrationFalloff).toBe(2);
    expect(loadStoredSettings(JSON.stringify({ crt: { aberrationFalloff: 4.5 } })).crt.aberrationFalloff).toBe(2);
    expect(loadStoredSettings(JSON.stringify({ crt: { aberrationFalloff: 'hard' } })).crt.aberrationFalloff).toBe(2);
  });

  it('accepts a phosphor color mode', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { colorMode: 'amber' } })).crt.colorMode).toBe('amber');
    expect(loadStoredSettings(JSON.stringify({ crt: { colorMode: 'green-p39' } })).crt.colorMode).toBe('green-p39');
  });

  it('validates persisted color mask settings', () => {
    const loaded = loadStoredSettings(JSON.stringify({ crt: { maskType: 'shadow', maskStrength: 0.4 } }));
    expect(loaded.crt.maskType).toBe('shadow');
    expect(loaded.crt.maskStrength).toBe(0.4);
    const invalid = loadStoredSettings(JSON.stringify({ crt: { maskType: 'dots', maskStrength: 2 } }));
    expect(invalid.crt.maskType).toBe('off');
    expect(invalid.crt.maskStrength).toBe(0.3);
  });

  it('accepts alternate bloom algorithm', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { bloomAlgorithm: 'soft' } })).crt.bloomAlgorithm).toBe('soft');
  });

  it('accepts a color profile', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { colorProfile: 'solarized-dark' } })).crt.colorProfile).toBe('solarized-dark');
    expect(loadStoredSettings(JSON.stringify({ crt: { colorProfile: 'cyberpunk' } })).crt.colorProfile).toBe('cyberpunk');
    expect(loadStoredSettings(JSON.stringify({ crt: { colorProfile: 'retrowave' } })).crt.colorProfile).toBe('cyberpunk');
    expect(loadStoredSettings(JSON.stringify({ crt: { colorProfile: 'zx-spectrum' } })).crt.colorProfile).toBe('cyberpunk');
  });

  it('preserves a selected console font', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { consoleFont: 'Cascadia Mono' } })).crt.consoleFont).toBe('Cascadia Mono');
  });

  it('preserves a selected console font size', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { consoleFontSize: 14 } })).crt.consoleFontSize).toBe(14);
  });

  it('defaults and validates cell size adjustments', () => {
    expect(loadStoredSettings(null).crt.cellWidthAdjustment).toBe(0);
    expect(loadStoredSettings(null).crt.cellHeightAdjustment).toBe(0);
    const loaded = loadStoredSettings(JSON.stringify({ crt: { cellWidthAdjustment: -8, cellHeightAdjustment: 16 } }));
    expect(loaded.crt.cellWidthAdjustment).toBe(-8);
    expect(loaded.crt.cellHeightAdjustment).toBe(16);
    const invalid = loadStoredSettings(JSON.stringify({ crt: { cellWidthAdjustment: -9, cellHeightAdjustment: 17 } }));
    expect(invalid.crt.cellWidthAdjustment).toBe(0);
    expect(invalid.crt.cellHeightAdjustment).toBe(0);
  });

  it('preserves the CRT emulation switch', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { crtEmulation: false } })).crt.crtEmulation).toBe(false);
  });

  it('sanitizes image-only final controls', () => {
    const loaded = loadStoredSettings(JSON.stringify({ crt: { imageBrightness: 1.25, imageContrast: 0.75, backgroundDesaturation: 0.6 } }));
    expect(loaded.crt.imageBrightness).toBe(1.25);
    expect(loaded.crt.imageContrast).toBe(0.75);
    expect(loaded.crt.backgroundDesaturation).toBe(0.6);
  });

  it('accepts imperfect signal strength only within its safe range', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { imperfectSignal: 0.4 } })).crt.imperfectSignal).toBe(0.4);
    expect(loadStoredSettings(JSON.stringify({ crt: { imperfectSignal: 2 } })).crt.imperfectSignal).toBe(0);
  });

  it('accepts hum-bar strength only within its safe range', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { humBar: 0.4 } })).crt.humBar).toBe(0.4);
    expect(loadStoredSettings(JSON.stringify({ crt: { humBar: 2 } })).crt.humBar).toBe(0);
  });

  it('accepts ambient glass light strength only within its safe range', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { ambientGlassLight: 0.4 } })).crt.ambientGlassLight).toBe(0.4);
    expect(loadStoredSettings(JSON.stringify({ crt: { ambientGlassLight: 2 } })).crt.ambientGlassLight).toBe(0);
  });

  it('accepts bezel highlight strength only within its safe range', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { bezelHighlight: 0.4 } })).crt.bezelHighlight).toBe(0.4);
    expect(loadStoredSettings(JSON.stringify({ crt: { bezelHighlight: 2 } })).crt.bezelHighlight).toBe(0.35);
  });

  it('accepts bezel thickness only within its safe range', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { bezelThickness: 5 } })).crt.bezelThickness).toBe(5);
    expect(loadStoredSettings(JSON.stringify({ crt: { bezelThickness: 15 } })).crt.bezelThickness).toBe(0);
    expect(loadStoredSettings(JSON.stringify({ crt: { bezelThickness: -1 } })).crt.bezelThickness).toBe(0);
  });

  it('accepts reflex-bar strength only within its safe range', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { reflexBar: 0.4 } })).crt.reflexBar).toBe(0.4);
    expect(loadStoredSettings(JSON.stringify({ crt: { reflexBar: 2 } })).crt.reflexBar).toBe(0.35);
    expect(loadStoredSettings(JSON.stringify({ crt: { reflexBar: -0.1 } })).crt.reflexBar).toBe(0.35);
    expect(loadStoredSettings(JSON.stringify({ crt: { reflexBarWidth: 0.98 } })).crt.reflexBarWidth).toBe(0.98);
    expect(loadStoredSettings(JSON.stringify({ crt: { reflexBarWidth: 0.8 } })).crt.reflexBarWidth).toBe(1);
    expect(loadStoredSettings(JSON.stringify({ crt: { reflexBarEnabled: true } })).crt.reflexBarEnabled).toBe(true);
  });

  it('migrates the channel switch roll switch to application settings', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { channelSwitchEffect: false } })).channelSwitchEffect).toBe(false);
    expect(loadStoredSettings(JSON.stringify({ channelSwitchEffect: true, crt: { channelSwitchEffect: false } })).channelSwitchEffect).toBe(true);
  });

  it('preserves bezel glow mode and rejects unknown values', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { bezelGlowMode: 'reflection' } })).crt.bezelGlowMode).toBe('reflection');
    expect(loadStoredSettings(JSON.stringify({ crt: { bezelGlowMode: 'invalid' } })).crt.bezelGlowMode).toBe('spill');
  });

  it('accepts valid cursor styles and falls back to block on invalid values', () => {
    expect(loadStoredSettings(null).crt.cursorStyle).toBe('block');
    expect(loadStoredSettings(JSON.stringify({ crt: { cursorStyle: 'underline' } })).crt.cursorStyle).toBe('underline');
    expect(loadStoredSettings(JSON.stringify({ crt: { cursorStyle: 'bar' } })).crt.cursorStyle).toBe('bar');
    expect(loadStoredSettings(JSON.stringify({ crt: { cursorStyle: 'invalid' } })).crt.cursorStyle).toBe('block');
    expect(loadStoredSettings(JSON.stringify({ crt: { cursorStyle: 123 } })).crt.cursorStyle).toBe('block');
  });

  it('accepts cursor blink only as a boolean', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { cursorBlink: false } })).crt.cursorBlink).toBe(false);
    expect(loadStoredSettings(JSON.stringify({ crt: { cursorBlink: 'no' } })).crt.cursorBlink).toBe(true);
  });

  it('accepts cursor brightness only within its safe range', () => {
    expect(loadStoredSettings(JSON.stringify({ crt: { cursorBrightness: 0.5 } })).crt.cursorBrightness).toBe(0.5);
    expect(loadStoredSettings(JSON.stringify({ crt: { cursorBrightness: 2 } })).crt.cursorBrightness).toBe(0);
  });

  it('loads a versioned preset and fills newly added fields from defaults', () => {
    const preset = loadPresetSettings(JSON.stringify({ version: 1, resolution: '640x480', crt: { consoleFont: 'Cascadia Mono', cursorStyle: 'bar' } }));
    expect(preset?.resolution).toBe('640x480');
    expect(preset?.crt.consoleFont).toBe('Cascadia Mono');
    expect(preset?.crt.cursorStyle).toBe('bar');
    expect(preset?.crt.curvature).toBe(DEFAULT_CRT_SETTINGS.curvature);
  });

  it('defaults old presets to seamless pseudographics and preserves an explicit off value through profile save/load', () => {
    const oldPreset = loadPresetSettings(JSON.stringify({ version: 1, resolution: '640x480', crt: {} }));
    expect(oldPreset?.crt.seamlessPseudographics).toBe(true);

    const disabled = loadPresetSettings(JSON.stringify({ version: 1, resolution: '640x480', crt: { seamlessPseudographics: false } }));
    expect(disabled?.crt.seamlessPseudographics).toBe(false);
    expect(equalPresetSettings(oldPreset!, disabled!)).toBe(false);
    expect(clonePresetSettings(disabled!).crt.seamlessPseudographics).toBe(false);

    const profile = profileFromLegacyPreset(disabled!);
    expect(profile.terminal.seamlessPseudographics).toBe(false);
    expect(loadPresetSettings(JSON.stringify(profile))?.crt.seamlessPseudographics).toBe(false);
  });

  it('preserves missing Lua palette references and warns once per catalog version', () => {
    const palette = { id: 'lua:users' as const, label: "User's", foreground: '#FFFFFF', background: '#000000', colors: Array(16).fill('#123456') };
    replaceLuaColorProfiles([palette]);
    const preset = loadPresetSettings(JSON.stringify({ version: 1, resolution: '640x480', crt: { colorProfile: 'lua:users' } }));
    expect(preset?.crt.colorProfile).toBe('lua:users');
    expect(JSON.parse(JSON.stringify(clonePresetSettings(preset!))).crt.colorProfile).toBe('lua:users');
    const warning = vi.fn();
    warnIfMissingColorProfile('lua:users', warning);
    expect(warning).not.toHaveBeenCalled();
    replaceLuaColorProfiles([]);
    expect(colorProfile('lua:users').id).toBe('windows-legacy');
    warnIfMissingColorProfile('lua:users', warning);
    warnIfMissingColorProfile('lua:users', warning);
    expect(warning).toHaveBeenCalledTimes(1);
    replaceLuaColorProfiles([palette]);
    replaceLuaColorProfiles([]);
    warnIfMissingColorProfile('lua:users', warning);
    expect(warning).toHaveBeenCalledTimes(2);
  });

  it('loads the canonical ScreenProfile preset and adapts it for the terminal runtime', () => {
    const preset = loadPresetSettings(JSON.stringify({
      schemaVersion: 1,
      virtualScreen: { modeId: '640x480' },
      terminal: { colorProfile: 'dos-vga', fontFamily: 'Cascadia Mono', fontSize: 14, cellWidthAdjustment: 0, cellHeightAdjustment: 0, cursorStyle: 'bar', cursorBrightness: 0 },
      crt: { curvature: 0.2 },
    }));
    expect(preset?.resolution).toBe('640x480');
    expect(preset?.crt.consoleFont).toBe('Cascadia Mono');
    expect(preset?.crt.consoleFontSize).toBe(14);
    expect(preset?.crt.curvature).toBe(0.2);
  });

  it('loads service fallbackFont or FallbackFont from preset and stored settings', () => {
    const preset1 = loadPresetSettings(JSON.stringify({ version: 1, resolution: '640x480', crt: { consoleFont: 'CustomFont', fallbackFont: 'SecondaryFont' } }));
    expect(preset1?.crt.consoleFont).toBe('CustomFont');
    expect(preset1?.crt.fallbackFont).toBe('SecondaryFont');

    const preset2 = loadPresetSettings(JSON.stringify({ version: 1, resolution: '640x480', crt: { consoleFont: 'CustomFont', FallbackFont: 'TertiaryFont' } }));
    expect(preset2?.crt.consoleFont).toBe('CustomFont');
    expect(preset2?.crt.fallbackFont).toBe('TertiaryFont');

    const preset3 = loadPresetSettings(JSON.stringify({ version: 1, resolution: '640x480', FallbackFont: 'RootFallbackFont', crt: { consoleFont: 'CustomFont' } }));
    expect(preset3?.crt.consoleFont).toBe('CustomFont');
    expect(preset3?.crt.fallbackFont).toBe('RootFallbackFont');
  });

  it('rejects malformed and unsupported presets without a partial state', () => {
    expect(loadPresetSettings('{broken')).toBeNull();
    expect(loadPresetSettings(JSON.stringify({ version: 2, resolution: '640x480', crt: {} }))).toBeNull();
    expect(loadPresetSettings(JSON.stringify({ version: 1, resolution: 'bad', crt: {} }))).toBeNull();
    expect(loadPresetSettings(JSON.stringify({ version: 1, resolution: '640x480', crt: [] }))).toBeNull();
    expect(DEFAULT_PRESET_SETTINGS.version).toBe(1);
  });
});
