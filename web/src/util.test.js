import { afterEach, describe, expect, it, vi } from 'vitest';
import { copyText } from './util.js';

afterEach(() => vi.unstubAllGlobals());

function stubClipboardFallback(execCommand, clipboard) {
  const textarea = { style: {}, select: vi.fn(), remove: vi.fn() };
  const focus = vi.fn();
  const body = { appendChild: vi.fn() };
  const dialog = { appendChild: vi.fn() };
  vi.stubGlobal('navigator', { clipboard });
  vi.stubGlobal('document', {
    activeElement: { closest: () => dialog, focus },
    body,
    createElement: () => textarea,
    execCommand,
  });
  return { dialog, focus, textarea };
}

describe('copyText', () => {
  it('reports a successful asynchronous clipboard write', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    vi.stubGlobal('navigator', { clipboard: { writeText } });
    await expect(copyText('payload')).resolves.toBe(true);
    expect(writeText).toHaveBeenCalledWith('payload');
  });

  it('reports failure when the legacy clipboard command returns false', async () => {
    stubClipboardFallback(() => false);
    await expect(copyText('payload')).resolves.toBe(false);
  });

  it('reports failure when the legacy clipboard command throws', async () => {
    stubClipboardFallback(() => { throw new Error('Clipboard blocked'); });
    await expect(copyText('payload')).resolves.toBe(false);
  });

  it('tries the legacy clipboard inside the focused dialog and restores focus', async () => {
    const clipboard = { writeText: vi.fn().mockRejectedValue(new Error('Clipboard blocked')) };
    const { dialog, focus, textarea } = stubClipboardFallback(() => true, clipboard);
    await expect(copyText('payload')).resolves.toBe(true);
    expect(dialog.appendChild).toHaveBeenCalledWith(textarea);
    expect(textarea.value).toBe('payload');
    expect(textarea.remove).toHaveBeenCalledOnce();
    expect(focus).toHaveBeenCalledWith({ preventScroll: true });
  });
});
