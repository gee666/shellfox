import assert from 'node:assert/strict';
import test from 'node:test';
import { nativePicker } from './macos-p4-dialog.mjs';

const openPanel = { role: 'AXWindow', subrole: 'AXStandardWindow', title: 'Open' };
const cancel = { role: 'AXButton', title: 'Cancel' };

test('recognizes and cancels the standalone AppKit panel', async () => {
  let visible = true;
  const picker = nativePicker((action, label) => {
    if (action === 'dialogs') return visible ? [openPanel, cancel] : [];
    assert.deepEqual([action, label], ['press', 'Cancel']);
    visible = false;
  });
  const rows = await picker.wait();
  assert.ok(rows.includes(openPanel));
  await picker.cancel();
  assert.equal(visible, false);
});

test('waits for the owned window after a transient accessibility failure', async () => {
  let reads = 0;
  const picker = nativePicker(action => {
    assert.equal(action, 'dialogs');
    if (++reads === 1) throw new Error('No accessible window from the owned fixture');
    return [openPanel, cancel];
  });
  assert.deepEqual(await picker.wait(), [openPanel, cancel]);
  assert.equal(reads, 2);
});

/** A panel whose Go To sheet takes `focusDelay` reads to focus its field and
 * `resolveDelay` reads to resolve a new value into its "path" list. Confirm
 * either selects the resolved file (Open enabled) or opens it directly. */
function goToPanel(file, { focusDelay = 0, resolveDelay = 0, opensDirectly = false } = {}) {
  const state = { log: [], sheet: false, reads: 0, text: '/Users/runner/tmp', resolved: '/Users/runner/tmp',
    sinceSet: 0, selected: false, visible: true };
  const search = { role: 'AXTextField', subrole: 'AXSearchField', focused: false, value: '' };
  const action = (name, ...values) => {
    if (name === 'dialogs') {
      if (!state.visible) return [];
      if (!state.sheet || ++state.reads <= focusDelay) {
        return [openPanel, cancel, search, { role: 'AXButton', title: 'Open', enabled: state.selected }];
      }
      if (state.text !== state.resolved && ++state.sinceSet > resolveDelay) state.resolved = state.text;
      const names = state.resolved.split('/').filter(Boolean).map(value => ({ role: 'AXStaticText', value }));
      return [openPanel, cancel, search, { role: 'AXSheet' }, { role: 'AXTextField', focused: true, value: state.text },
        { role: 'AXStaticText', value: 'Go to:' }, { role: 'AXList', description: 'path' }, ...names,
        { role: 'AXButton', title: 'Open', enabled: false }];
    }
    state.log.push([name, ...values]);
    if (name === 'dialog-key' && values[0] === 5) state.sheet = true;
    else if (name === 'dialog-set-text') {
      assert.ok(state.sheet && state.reads > focusDelay, 'set before the Go To field had focus');
      state.text = values[0];
    } else if (name === 'dialog-confirm') {
      assert.equal(state.resolved, file, 'confirmed before the sheet resolved the file');
      state.sheet = false;
      if (opensDirectly) state.visible = false;
      else state.selected = true;
    } else {
      assert.deepEqual([name, ...values], ['press', 'Open']);
      assert.ok(state.selected);
      state.visible = false;
    }
  };
  return { state, picker: nativePicker(action) };
}

test('chooses a file through the Go To sheet once it resolved that file, then presses Open', async () => {
  const file = '/Users/runner/upload/fixture.bin';
  const { state, picker } = goToPanel(file, { focusDelay: 2, resolveDelay: 2 });
  await picker.choose(file);
  assert.equal(state.visible, false);
  assert.deepEqual(state.log, [['dialog-key', 5, 'cs'], ['dialog-set-text', file], ['dialog-confirm'],
    ['press', 'Open']]);
});

test('accepts a panel that opens the Go To file directly', async () => {
  const file = '/Users/runner/upload/fixture.bin';
  const { state, picker } = goToPanel(file, { opensDirectly: true });
  await picker.choose(file);
  assert.equal(state.visible, false);
  assert.ok(!state.log.some(([name]) => name === 'press'), 'Open must not be pressed on a dismissed panel');
});

test('verifies the real overwrite sheet when AppKit does not acknowledge Save', async () => {
  const name = 'fixture.txt';
  let step = 'save';
  const picker = nativePicker((action, value) => {
    if (action === 'dialogs') {
      if (step === 'save') return [{ role: 'AXTextField', value: name }];
      return step === 'confirm' ? [{ role: 'AXButton', title: 'Replace' }] : [];
    }
    assert.equal(action, 'press');
    if (value === 'Save') { step = 'confirm'; throw new Error('AXPress could not complete'); }
    assert.equal(value, 'Replace');
    step = 'closed';
  });
  await picker.save(name);
  await picker.replace(true);
  assert.equal(step, 'closed');
});

test('declining the overwrite sheet cancels the sheet, then the Save panel', async () => {
  const name = 'fixture.txt';
  const savePanel = [{ role: 'AXWindow', title: 'Save' }, { role: 'AXTextField', value: name }, cancel];
  let step = 'save';
  const presses = [];
  const picker = nativePicker((action, value) => {
    if (action === 'dialogs') {
      if (step === 'confirm') return [...savePanel, { role: 'AXButton', title: 'Replace' }];
      return step === 'closed' ? [] : savePanel;
    }
    assert.equal(action, 'press');
    presses.push(value);
    if (value === 'Save') step = 'confirm';
    else step = step === 'confirm' ? 'panel' : 'closed';
  });
  await picker.save(name);
  await picker.replace(false);
  assert.deepEqual(presses, ['Save', 'Cancel', 'Cancel']);
});
