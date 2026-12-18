import assert from 'node:assert/strict';
import path from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';

export async function eventually(label, read, predicate, ms = 20_000) {
  const deadline = Date.now() + ms;
  let last, timeout;
  while (Date.now() < deadline) {
    try {
      last = await read();
      if (predicate(last)) return last;
    } catch (error) {
      if (!/ETIMEDOUT|No accessible window from the owned fixture/.test(String(error))) throw error;
      timeout = error;
    }
    await delay(300);
  }
  if (last === undefined && timeout) throw timeout;
  assert.fail(`${label}: ${JSON.stringify(last)?.slice(0, 4000)}`);
}

const label = row => row.title || row.description;
// macOS virtual key codes.
const keys = { g: 5, return: 36 };

export function nativePicker(action) {
  const read = () => action('dialogs');
  const cancelButton = rows => rows.some(row => row.role === 'AXButton' && label(row) === 'Cancel');
  const dialog = rows => cancelButton(rows) && rows.some(row =>
    row.subrole === 'AXDialog' || row.role === 'AXDialog' || row.role === 'AXSheet' ||
    (row.role === 'AXWindow' && ['Open', 'Save', 'Save As'].includes(row.title)));
  const dismissed = () => eventually('native picker dismissed', read, rows => rows.length === 0);
  const confirmation = rows => rows.some(row => row.role === 'AXButton' && label(row) === 'Replace');
  const openEnabled = rows => rows.some(row => row.role === 'AXButton' && label(row) === 'Open' && row.enabled);
  const confirmOpen = async (ms = 20_000) => {
    await eventually('native Open enabled', read, openEnabled, ms);
    try { action('press', 'Open'); }
    catch (error) {
      await dismissed().catch(() => { throw error; });
      return;
    }
    await dismissed();
  };
  const goTo = rows => rows.find(row => row.focused === true && ['AXTextField', 'AXComboBox'].includes(row.role) &&
    row.subrole !== 'AXSearchField');
  // The Go To sheet shows what Return will open as a "path" list of names.
  const resolved = rows => {
    const start = rows.findIndex(row => row.role === 'AXList' && row.description === 'path');
    const names = [];
    for (const row of start < 0 ? [] : rows.slice(start + 1)) {
      if (row.role !== 'AXStaticText') break;
      names.push(row.value);
    }
    return names;
  };
  // Clicking a file row depends on the view mode, scrolling and on the pointer
  // reaching the panel, and synthetic typing into the Go To sheet (Cmd-Shift-G)
  // drops characters. Set its field through accessibility instead and press
  // Return only once the sheet has resolved that exact file.
  const choose = async file => {
    const parts = file.split('/').filter(Boolean);
    action('dialog-key', keys.g, 'cs');
    await eventually('native Go To field focused', read, rows => Boolean(goTo(rows)));
    action('dialog-set-text', file);
    await eventually(`native Go To resolved ${file}`, read, rows => {
      const names = resolved(rows);
      return goTo(rows)?.value === file && names.length > 0 &&
        names.every((name, index) => name === parts[parts.length - names.length + index]);
    });
    action('dialog-key', keys.return, '-');
    // AppKit either selects the file in the panel or opens it directly.
    const rows = await eventually(`native picker selected ${path.basename(file)}`, read,
      rows => rows.length === 0 || (!goTo(rows) && openEnabled(rows)));
    if (rows.length) await confirmOpen();
  };
  return {
    wait: () => eventually('owned native file dialog', read, dialog, 60_000),
    visible: () => dialog(read()),
    cancel: async () => { action('press', 'Cancel'); await dismissed(); },
    choose,
    confirmOpen,
    async save(name) {
      // The collapsed AppKit save panel can hide the suffix. Verify the
      // actual path, including its extension, after confirming the save.
      await eventually('sanitize and prefill download filename', read, rows => rows.some(row =>
        row.role === 'AXTextField' && (row.value === name || (row.focused && row.value === path.parse(name).name))));
      try { action('press', 'Save'); }
      catch (error) {
        // AppKit can display the overwrite sheet without completing AXPress.
        await eventually('native Save opened the overwrite sheet', read, confirmation).catch(() => { throw error; });
      }
    },
    async replace(accept) {
      await eventually('native overwrite confirmation', read, confirmation);
      if (accept) action('press', 'Replace');
      else {
        action('press', 'Cancel');
        const remaining = await eventually('overwrite confirmation dismissed', read, rows => !confirmation(rows));
        if (dialog(remaining)) action('press', 'Cancel');
      }
      await dismissed();
    },
    dismissed,
  };
}
