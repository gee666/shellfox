import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { eventually } from './macos-p4-dialog.mjs';
import { exerciseTransfers } from './macos-p4-transfers.mjs';
import { startRustPeer } from './macos-p4-rust-peer.mjs';

export const named = (tree, name) => tree.find(node => node.title === name || node.description === name ||
  (node.role === 'AXStaticText' && node.value === name));
export const observed = (shot, value) => shot.lines.find(row => row.text.toLowerCase().includes(value.toLowerCase()));

/** The transfers section: native transfers with an isolated peer, then a peer
 * draft kept through a listener cycle and refused once its file changed.
 * `onPeer` receives the peer as soon as it starts, so the caller can close it. */
export async function runPeerTransfers({ cli, helper, testcontrol, env, dir, data, picker, action, tree, key,
  press, node, editor, focusEditor, go, shot, transfer, onPeer }) {
  // Presses once; a repaint may already have removed the control.
  const pressIfPresent = name => {
    try { action('press-control', name); }
    catch (error) {
      if (!String(error).includes(`No ${name} control in an owned window`)) throw error;
    }
  };
  // A transport failure after the listener cycle can retire the peer source at
  // any moment, so the next step is read from the current tree each time. Both
  // the live and the retired panel keep the draft until it is discarded here.
  const discardDraft = () => eventually('draft discarded and Files closed', () => {
    const rows = tree();
    const next = ['Discard changes', 'Discard old draft and switch Files', 'Close file sidebar']
      .find(name => named(rows, name)?.enabled === true);
    if (!next) return rows;
    pressIfPresent(next);
    return null;
  }, rows => rows !== null && !named(rows, 'File sidebar'), 40_000);
  await press('Close file sidebar');
  await node('File sidebar', value => !value);
  const peer = await startRustPeer({ cli, helper, testcontrol, env, parent: dir, viewerData: data });
  onPeer(peer);
  await peer.connect();
  await press('Select session P4 peer A');
  await press('Files');
  await go(peer.a, peer.a);
  await exerciseTransfers({ parent: dir, home: env.HOME, remote: peer.a, picker, shot,
    openUpload: () => transfer('Upload file'),
    openDownload: () => transfer('Download selected file'),
    async selectRemote(name) {
      await go(path.join(peer.a, name), peer.a);
      await shot('20-peer-binary', capture => observed(capture, 'Binary file'));
    },
    pressUpload: () => press('Upload file'),
    waitUploading: () => node('Cancel transfer', value => value?.enabled === true),
    cancelUpload: () => press('Cancel transfer'),
    idle: () => node('Upload file', value => value?.enabled === true),
  });
  await go(path.join(peer.a, 'scope.txt'), peer.a);
  // Every peer Files request so far, upload chunks and the lookups after the
  // cancelled upload included, must answer within 2 s (the UI log names slower ones).
  const slow = (await readFile(path.join(`${data}.logs`, 'ui.log'), 'utf8')).split('\n').filter(line => line.includes('Peer file request'));
  assert.deepEqual(slow, [], 'Peer file requests answered slowly');
  await focusEditor('Draft on peer A\n');
  const draft = 'Unsaved P4 peer draft\n';
  key('a', 'c');
  action('paste', draft);
  await editor(draft);
  await press('Select session P4 peer B');
  await go(peer.b, peer.b);
  // Ordinary tabs on one peer share Files. Browsing B must keep A's draft.
  await editor(draft);
  assert.equal(await readFile(path.join(peer.b, 'scope.txt'), 'utf8'), 'Original on peer B\n');
  await press('Local sessions');
  await press('Select session P4 peer A');
  await go(peer.a, peer.a);
  await editor(draft);
  const peerSession = 'Select session P4 peer A';
  await node(peerSession);
  await peer.cycleListener(async () => {
    await eventually('desktop observed the stopped peer listener', tree,
      rows => named(rows, 'Peer connection') && !named(rows, peerSession), 75_000);
    await shot('24-peer-listener-offline');
  });
  await node(peerSession);
  await editor(draft);
  const savedPeerFile = path.join(peer.a, 'scope.txt');
  assert.equal(await readFile(savedPeerFile, 'utf8'), 'Draft on peer A\n');
  await shot('24-peer-draft-retained');
  await press('Local sessions');
  const external = 'Written by the isolated peer host while the draft was hidden\n';
  await writeFile(savedPeerFile, external);
  await press('Select session P4 peer A');
  // A transport failure after the listener cycle may re-pair the peer while the
  // draft is hidden. Files then keeps the draft off the new connection instead.
  // The retired panel also shows while the reselected tab attaches; only the
  // revalidated conflict offers Resume draft, so wait for that settled state.
  const retired = rows => named(rows, 'Resume draft');
  const returned = await eventually('draft returned to its source', tree,
    rows => retired(rows) || named(rows, 'File contents')?.value === draft);
  if (retired(returned)) {
    await shot('25-peer-draft-conflict', capture => observed(capture, 'changed while disconnected'));
    assert.equal(await readFile(savedPeerFile, 'utf8'), external);
  } else {
    const conflict = rows => rows.some(row => [row.title, row.description, row.value].some(label =>
      typeof label === 'string' && /changed on disk|file conflict/i.test(label)));
    // The source can still retire here; the bytes check below holds either way.
    const offline = rows => named(rows, 'Discard old draft and switch Files');
    const visible = await eventually('draft revision checked after returning to the source', tree,
      rows => conflict(rows) || offline(rows) || named(rows, 'Save file')?.enabled);
    if (!conflict(visible) && !offline(visible)) pressIfPresent('Save file');
    await eventually('conflict refused the stale draft', tree, rows => conflict(rows) || offline(rows));
    await shot('25-peer-draft-conflict');
    assert.equal(await readFile(savedPeerFile, 'utf8'), external);
  }
  await discardDraft();
  await press('Local sessions');
}
