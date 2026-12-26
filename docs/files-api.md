# Files

## Using the panel

The folder icon opens or hides Files. It starts in the selected session's working directory, or the host's home directory. File requests may name `~` or `~/…`; the host resolves them to its own account home, so a phone or CLI never needs to know that path first. Terminal file links open in the same panel, including source positions such as `#L12C3` and `:12:3`. The path entry is shared with the new-session folder picker.

A folder shows up to 10,000 entries, with a note above them when there are more. A file outside that limit still opens by its path.

### Finding a linked file

Agents often print a file name relative to some other folder, as in `Directory: out/render/` followed by `a.png, b.mp3`. A relative link is looked for on the host in this order, and the first file that exists opens:

1. The tab's current directory (as reported by the shell), its launch directory, then the session's.
2. Folders named in the visible text around the link, nearest line first. A mentioned file path counts as its folder.
3. Folders where earlier links were found, most recent first, including a match you picked from a list. Repeating a link, or naming another file in the same folder, then needs no search. The host keeps up to 32 of them in memory until it restarts.
4. The home folder.
5. A search down the project: the repository containing the tab's directory (never above home or at a drive root), or that directory itself. It reads folders breadth-first on a few threads and gives up after 150 ms or 40,000 folders. It skips hidden folders unless the link names one, `node_modules` and similar dependency folders, virtual environments (`pyvenv.cfg`), cache folders (`CACHEDIR.TAG`, such as Cargo's `target`), and `AppData` and `Library` under home. Symlinks and junctions are not followed.

When the search finds several files, the one whose folder names appear most often as words in the text around the link opens. If none stands out, or the search ran out of time, Files lists up to 12 matches to pick from. If nothing matches, the not-found message shows the path joined to the tab's directory. Absolute and `~/` links are only checked, never searched for. A host older than this lookup opens the plain joined path, as before.

Text has a wrap toggle that changes only the display. In image and SVG previews, use − and + to zoom from 25% to 800%. Select the percentage to fit the image again. Scroll to pan on desktop, or pinch and drag on mobile. Zoom never changes the saved file. The image editor has rotate, flip, crop and reset, with Save last. Mobile uses separate browser and file pages, one compact toolbar, and a More menu for secondary actions.

## Where files live

File operations run on the selected Shellfox host, desktop or headless, under that host's account and file permissions. A remote viewer never resolves paths against its own filesystem. WSL paths keep their tab's distribution and are never reinterpreted as Windows paths. Nested SSH/SFTP browsing is not implemented; connect that machine as a host instead.

Previews are held in the viewer's memory, not written to Downloads. Unsaved drafts live in memory until saved or discarded; a crash can lose them. Download explicitly saves a device file. Upload reads a picked file and never modifies it.

A download is named after the file you clicked or tapped, not after the host's reply. If the host answers for a file with another name (case aside), the download is refused. Bidi controls and zero-width characters are removed from the suggested name, which is capped at 255 bytes, and from names shown in listings. Mobile takes the MIME type from the extension, not from the host. On Windows the saved file gets a `Zone.Identifier` stream (Internet zone) and on macOS a `com.apple.quarantine` attribute, so the system warns before opening it. If marking fails the file is kept and the failure is logged.

Image previews must be PNG, JPEG, GIF, WebP, ICO or AVIF, and the type the host declares must match the file's content. They are decoded on the viewer within 16384 px per side and 256 MiB, and GIFs show only their first frame. Remote SVG is drawn only by a renderer that cannot load local or network resources. Markdown previews load at most 100 images, 32 MiB of image files and 256 MiB of decoded images per document, two at a time.

Mobile applies the same type and content check, and reads the pixel size from the file header before decoding: at most 16384 px per side and 16 megapixels (64 MiB decoded), since Android cannot draw larger bitmaps. GIFs animate there. SVG files and SVG assets are drawn only as images inside the sandboxed preview, which loads nothing. HTML and Markdown previews on mobile embed at most 100 assets and 8 MiB of encoded asset data per document, one at a time.

HTML and Markdown previews get their sibling assets from the host, limited to the file's folder and an allowlist of types. Linux desktops show HTML source only. On Windows, macOS, Android and iOS, HTML runs in a sandbox on the viewing device with no native bridge or host commands. It opens with scripts off, including from a terminal link; Run scripts (desktop toolbar, mobile More menu) turns them on for the open file. Local files follow the same rule, since a local HTML file is often a download or a checkout from elsewhere. The page's policy denies fetch, sockets, remote assets, forms and navigation, and asks for `webrtc 'block'`. Markup that could contact a host without script is disabled before display: `<link>` other than stylesheets and icons (so no preconnect, prefetch, preload or DNS prefetch), `ping` and `attributionsrc` attributes, and every `<meta http-equiv>` except Content-Type. Chromium and WebKit ignore that directive today, so a page with scripts on can still open WebRTC connections on macOS, Android and iOS. Windows previews start WebView2 with no DNS and no unproxied WebRTC UDP, which closes that path. The list of unavailable assets stops at 50 entries.

## Saving and conflicts

Every save carries the SHA-256 revision the editor read. The host writes a private temp file next to the target, flushes it, checks that the target still has that revision, and renames the temp file over it. A changed file fails with `FILE_CONFLICT`; nothing is retried. Create mode never overwrites an existing name. The replacement keeps the old file's owner and permissions (DACL on Windows, mode and ACL on Unix), and read-only targets are refused.

## Limits

| Operation | Limit |
| --- | --- |
| Inline text read/write | 128 KiB |
| Inline preview and asset | 2 MiB |
| Inline image save | 512 KiB |
| Editor text (chunked) | 8 MiB of UTF-8 |
| Editor image and each preview asset | 64 MiB |
| Upload/download | 256 MiB by default, up to 1 GiB (`SHELLFOX_FILE_TRANSFER_MAX_BYTES`) |
| Transfer chunk | 192 KiB |
| Open transfers | 2 per owner, 8 per host |
| Idle transfer | 5 minutes |
| Directory listing, per reply | 500 entries or 256 KiB |
| Directory listing, per folder in the apps | 10,000 entries |

## Wire API

The host serves `list`, `read`, `write`, `writeImage` and `readAsset`, plus streaming transfers and link lookup:

- `list({path, offset?})` returns one page of a folder: folders first, then by name. If `truncated` is true, ask for the next page with `offset` set to the number of entries read so far and `path` set to the returned one. Leave `offset` out of the first request: a host older than paging refuses it, and the apps then show only its first page.
- `beginRead({path, assetPath?})` returns metadata and a `transferId`.
- `readChunk({transferId, offset})` returns data, the next offset and EOF.
- `beginWrite({path, size, mode, revision?, content, mimeType?})` opens a staged create or a revision-checked replace.
- `writeChunk({transferId, offset, data})` appends the next chunk. Repeating the last chunk exactly is a no-op.
- `finishWrite({transferId})` validates and commits. A repeated finish returns the first result.
- `cancelTransfer({transferId})` drops the transfer and its temp file.
- `resolveFileLink({sessionId?, tabId?, path, context})` finds the file a relative terminal link names, as described in [Finding a linked file](#finding-a-linked-file). `context` holds at most 64 visible lines, 8 KiB in total, nearest first. It returns `{kind: "found", path}`, `{kind: "choices", paths}` with 1 to 12 paths, or `{kind: "missing"}`. It needs a full-account approval and is allowed for view-only devices.

Transfer IDs are bound to the connection that opened them, and approval is checked again just before a write commits. Request structs reject unknown fields.

## Rust crate

`shellfox-files` implements all of this. `FileService::approved_root(path, access)` scopes requests to one directory. `local_desktop` and `approved_full_account` grant the account's own paths and are for trusted host code only. `revoke()` waits for a commit in progress and then denies everything.

`shellfox_files::private` creates, reads and replaces the host's own owner-only files. `FileService::private_root` creates an app data directory privately, and `private_scope` wraps a held private directory for leaf reads and writes.

These checks protect against other users and against path tricks in requests: traversal, links, junctions and aliased names. They do not make the account a sandbox. Another process running as the same user can still change a file between the final check and the rename.
