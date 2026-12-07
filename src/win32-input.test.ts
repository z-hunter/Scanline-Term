import { describe, expect, it } from 'vitest';
import { win32InputKey, win32InputText } from './win32-input';

const key = (code: string, overrides: Partial<KeyboardEvent> = {}) => ({ key: code, code, altKey: false, ctrlKey: false, shiftKey: false, repeat: false, ...overrides } as KeyboardEvent);

describe('Win32 Input Mode encoding', () => {
  it('releases each layout-independent text character so repeated characters stay distinct', () => {
    expect(win32InputText('&&')).toBe('\x1b[0;0;38;1;0;1_\x1b[0;0;0;0;0;1_\x1b[0;0;38;1;0;1_\x1b[0;0;0;0;0;1_');
  });

  it('encodes Ctrl+H for VK events with empty code and physical code events while keeping lock modifiers', () => {
    const locks = (name: string) => name === 'CapsLock' || name === 'NumLock';
    const injectedH = key('h', { code: '', keyCode: 72, which: 72, ctrlKey: true, getModifierState: locks });
    const physicalH = key('h', { code: 'KeyH', keyCode: 72, which: 72, ctrlKey: true, getModifierState: locks });
    expect(win32InputKey(injectedH, true)).toBe('\x1b[72;0;8;1;168;1_');
    expect(win32InputKey(injectedH, false)).toBe('\x1b[72;0;8;0;168;1_');
    expect(win32InputKey(physicalH, true)).toBe('\x1b[72;35;8;1;168;1_');
    expect(win32InputKey(physicalH, false)).toBe('\x1b[72;35;8;0;168;1_');
  });

  it('preserves modifier-only down/up events and standard virtual keys', () => {
    expect(win32InputKey(key('ControlLeft', { key: 'Control', ctrlKey: true }), true)).toBe('\x1b[17;29;0;1;8;1_');
    expect(win32InputKey(key('ControlLeft', { key: 'Control' }), false)).toBe('\x1b[17;29;0;0;0;1_');
    expect(win32InputKey(key('AltLeft', { key: 'Alt' }), true)).toBe('\x1b[18;56;0;1;2;1_');
    expect(win32InputKey(key('AltLeft', { key: 'Alt' }), false)).toBe('\x1b[18;56;0;0;0;1_');
    expect(win32InputKey(key('AltRight', { key: 'AltGraph' }), true)).toBe('\x1b[18;56;0;1;1;1_');
    expect(win32InputKey(key('AltRight', { key: 'AltGraph' }), false)).toBe('\x1b[18;56;0;0;0;1_');
    expect(win32InputKey(key('ContextMenu', { key: 'ContextMenu' }), true)).toBe('\x1b[93;93;0;1;0;1_');
    expect(win32InputKey(key('ContextMenu', { key: 'ContextMenu' }), false)).toBe('\x1b[93;93;0;0;0;1_');
    expect(win32InputKey(key('KeyC', { key: 'c', ctrlKey: true }), true)).toBe('\x03');
    expect(win32InputKey(key('KeyC', { key: 'c' }), false)).toBe('');
    expect(win32InputKey(key('KeyC', { key: 'c' }), true)).toBe('\x1b[67;46;99;1;0;1_');
    expect(win32InputKey(key('KeyC', { key: 'c' }), false)).toBe('\x1b[67;46;99;0;0;1_');
    expect(win32InputKey(key('Enter', { key: 'Enter' }), true)).toBe('\x1b[13;28;13;1;0;1_');
    expect(win32InputKey(key('Backspace', { key: 'Backspace' }), true)).toBe('\x1b[8;14;8;1;0;1_');
    expect(win32InputKey(key('ArrowUp', { key: 'ArrowUp' }), true)).toBe('\x1b[38;72;0;1;0;1_');
    expect(win32InputKey(key('F1', { key: 'F1' }), true)).toBe('\x1b[112;59;0;1;0;1_');
  });

  it('does not let a stale Ctrl+C swallow an ordinary C keyup', () => {
    expect(win32InputKey(key('KeyC', { key: 'c', ctrlKey: true }), true)).toBe('\x03');
    expect(win32InputKey(key('KeyC', { key: 'c' }), true)).toBe('\x1b[67;46;99;1;0;1_');
    expect(win32InputKey(key('KeyC', { key: 'c' }), false)).toBe('\x1b[67;46;99;0;0;1_');
  });

  it('preserves the side of Ctrl for modified keys', () => {
    expect(win32InputKey(key('ControlRight', { key: 'Control', ctrlKey: true }), true)).toBe('\x1b[17;29;0;1;4;1_');
    expect(win32InputKey(key('KeyA', { key: 'a', ctrlKey: true }), true)).toBe('\x1b[65;30;1;1;4;1_');
    expect(win32InputKey(key('KeyA', { key: 'a', ctrlKey: true }), false)).toBe('\x1b[65;30;1;0;4;1_');
    expect(win32InputKey(key('ControlRight', { key: 'Control' }), false)).toBe('\x1b[17;29;0;0;0;1_');
  });

  it('preserves the other Ctrl bit on a Control keyup', () => {
    win32InputKey(key('ControlLeft', { key: 'Control', ctrlKey: true }), true);
    win32InputKey(key('ControlRight', { key: 'Control', ctrlKey: true }), true);
    expect(win32InputKey(key('ControlRight', { key: 'Control' }), false)).toBe('\x1b[17;29;0;0;8;1_');
    expect(win32InputKey(key('KeyA', { key: 'a', ctrlKey: true }), false)).toBe('\x1b[65;30;1;0;8;1_');
    expect(win32InputKey(key('ControlLeft', { key: 'Control' }), false)).toBe('\x1b[17;29;0;0;0;1_');
  });

  it('emits both Ctrl bits when both Control keys are held', () => {
    win32InputKey(key('ControlLeft', { key: 'Control', ctrlKey: true }), true);
    expect(win32InputKey(key('ControlRight', { key: 'Control', ctrlKey: true }), true)).toBe('\x1b[17;29;0;1;12;1_');
  });
});
