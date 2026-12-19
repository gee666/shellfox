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
  const recorded = [];
  const picker = nativePicker((action, value) => {
    if (action === 'dialogs') {
      if (step === 'confirm') return [...savePanel, { role: 'AXButton', title: 'Replace' }];
      return step === 'closed' ? [] : savePanel;
    }
    assert.equal(action, 'press');
    presses.push(value);
    if (value === 'Save') step = 'confirm';
    else step = step === 'confirm' ? 'panel' : 'closed';
  }, label => recorded.push([label, step]));
  await picker.save(name);
  await picker.replace(false);
  assert.deepEqual(presses, ['Save', 'Cancel', 'Cancel']);
  // Evidence is taken after each action, in the state that action produced.
  assert.deepEqual(recorded, [['save-pressed', 'confirm'], ['replace-shown', 'confirm'],
    ['replace-declined', 'panel'], ['save-cancelled', 'closed']]);
});
