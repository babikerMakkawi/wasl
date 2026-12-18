# Thrust browser extension and media capture: research (18 December 2026)

Marks used below:
- **[V]** read in the linked source today.
- **[C]** read in the source code of the linked project today (what the code does, not what its docs claim).
- **[I]** my inference or general knowledge. Test or confirm it before relying on it.

Nothing here was run against a real video. No media file was joined or played during this research.

---

## PART A. Recommended design, in build order

### The short version
1. Firefox support, and "Send links from this page". Small, no new engine work.
2. Media detector for plain files (mp4, mp3, webm ...) with a list in the popup.
3. HLS engine in Rust: join to `.ts` or fragmented `.mp4`.
4. Joining of separate audio + video, then DASH on the same segment downloader.
5. Optional yt-dlp helper, inside the app only, installed by the user.
6. Store submission. The store build never touches YouTube.

### Four things that change the plan
- **The Chrome Web Store names YouTube.** Its rejection guide lists "The extension is facilitating download of YouTube videos" as a common reason for removal, and advises unpublishing if that is the main function. [V, page dated 2026-12-12](https://developer.chrome.com/docs/webstore/troubleshooting). XDM therefore hard-blocks YouTube domains in its extension and gives the store as the reason in a code comment. [C](https://github.com/subhra74/xdm/blob/HEAD/browser-extension/chrome-extension/blocked-sites.js)
- **`m3u8-rs` does not carry the key forward.** In 6.0.1 the `key` and `map` fields are filled only on the first segment after the tag, then reset to `None`. [C, parser.rs lines 394-459](https://github.com/rutgersc/m3u8-rs/blob/HEAD/src/parser.rs). RFC 8216 says the tag applies to all following segments. A naive reader would save encrypted bytes as if they were clear: a wrong file. Several KEY lines before one segment also collapse into the last one, which can hide a DRM line.
- **A download manager can join audio + video in its own code.** XDM 9 says it muxes HLS and DASH to MP4 "without ffmpeg". [V](https://github.com/subhra74/xdm#readme). So Thrust does not have to ship ffmpeg.
- **Firefox gives `downloads.onCreated` less information.** `danger` is always `"safe"`, there is no `finalUrl`, and the size may be unknown. The danger check in `rules.js` would silently do nothing there. [C, Firefox source](https://github.com/mozilla-firefox/firefox/blob/main/toolkit/components/extensions/parent/ext-downloads.js)

### Step 1a. Firefox build of today's extension
- **How:** one source folder, two manifests made by a small script. Keep the code event-driven and free of DOM use, so it runs in a service worker and in an event page.
- **Permissions:** as now, plus `webRequestBlocking` if the Firefox build decides at the response headers (below).
- **Changes in `gui/src/bridge.rs`:**
  - a second host manifest file with `allowed_extensions: ["thrust@..."]` instead of `allowed_origins`;
  - registry key `HKCU\Software\Mozilla\NativeMessagingHosts\com.thrust.host`;
  - `started_by_browser()` must also accept Firefox: argument 1 is the manifest **path**, argument 2 is the add-on ID. Today it accepts only `chrome-extension://<ID>/`, so under Firefox the program would not act as the messenger.
  - The "leave the job" flag already in `open_window()` is what MDN asks for in Firefox. Keep it.
- **Main trap:** deciding on `onCreated` alone. Use `webRequest.onHeadersReceived` (main_frame, sub_frame) to remember size, type and `Content-Disposition`. Firefox still allows blocking there, so it can also decide before the save dialog, as Gopeed does. [C](https://github.com/GopeedLab/browser-extension/blob/HEAD/background/index.ts) Keep pause-then-hand-over as the fallback.
- **Second trap:** containers. Pass `item.cookieStoreId` as `storeId` to `cookies.getAll`, or the wrong login is sent. [I, from the documented fields]
- **Test:** `web-ext run`; the existing `test.mjs` with a Firefox-shaped item (no `finalUrl`, `totalBytes: -1`, `danger: "safe"`); a file of unknown size; a container tab; app closed.

### Step 1b. "Send links from this page"
- **How:** toolbar button or menu, then `chrome.scripting.executeScript` in the open tab, then an extension page with a filterable list, then the chosen links go to the app.
- **Permissions:** add only `scripting`. `activeTab` is the least-permission pattern, but Thrust already holds `http(s)://*/*`, so it gains nothing today. If host access is ever made optional, this feature keeps working with `activeTab` + `scripting`.
- **Main trap:** message size. `bridge.rs` has `LONGEST = 256 KiB`, and `host()` ends on a longer message. 1,000 long signed links plus cookies can pass that. Send in batches, or raise the limit for this message only.
- **Second trap:** cookies. Fetch them per link's own host in the background, never the page's cookies for all links.
- **Test:** a local page with relative links, `<base href>`, `srcset` with commas in the URLs, a lazy image, shadow DOM, `download="name"`, links without endings, 5,000 links, the same link with a `#fragment`, `javascript:` and `blob:` links.

### Step 2. Media detector for plain files
- **How:** non-blocking `webRequest.onResponseStarted` (or `onHeadersReceived`) for `media`, `xmlhttprequest`, `other`, `object`. Keep a per-tab list in `storage.session`, show a badge count and a list in the popup. An IDM-style button over the player can come later, as an option.
- **Permissions:** none new (webRequest and hosts exist). A floating button needs a content script on all pages.
- **Main trap:** offering segments as if they were videos. Use the grouping rules in B1.
- **Second trap:** the service worker stops after 30 idle seconds and loses its variables. [V](https://developer.chrome.com/docs/extensions/develop/concepts/service-workers/lifecycle) The present `forms` Map in `background.js` has this problem too: once the worker stops, "answer to a form" is forgotten, although the comment says five minutes. Put it in `storage.session`.
- **Test:** local server with mp4 in `<video>`, mp4 with ranges (one entry, not twenty), wrong content-type, no content-length, replay from cache, and a worker restart between detection and click.

### Step 3. HLS in the engine
- **How:** new module `hls` on top of the existing connection, retry and journal code. One job = one media playlist = N segments, each a piece in the journal.
  - Order: load playlist, DRM check on the **raw text**, choose quality and audio, download init and segments, decrypt AES-128, write in order.
  - Output: TS segments into `.ts`; fMP4 into a fragmented `.mp4`. Normal MP4 comes with step 4.
- **Permissions:** none. The extension sends playlist address, page title, page address, user agent and cookies for that host. Add an optional `playlist_text` field later, because some CDNs sign a playlist link for one request only and answer 403 the second time. [C, XDM comment](https://github.com/subhra74/xdm/blob/HEAD/browser-extension/chrome-extension/hls-hook.js)
- **Main trap:** the key carry-forward described above, the IV from the media sequence number, and cookies for keys and segments on other hosts. Cookies go only to their own host.
- **Second trap:** `Accepted` means "the file is really coming". For HLS define it as "playlist, key and first segment were received".
- **Test:** extend the misbehaving server: AES-128 with and without IV, key rotation, `METHOD=NONE` after encryption, byte-range segments, changed `EXT-X-MAP`, discontinuity, 404 in the middle, playlist expiry, growing list, a FairPlay line. Compare a hash of the joined result with a known file.

### Step 4. Audio + video joining, then DASH
- **Joining:** `shiguredo_mp4` is the best fit I found: fMP4 reading and MP4 writing, zero dependencies, no I/O of its own, composition offsets and edit lists. MPEG-TS needs `mpeg2ts` for reading plus our own small conversion (Annex B to length-prefixed, ADTS header removal).
- **DASH:** parse with `dash-mpd-core` (parser only) and download with Thrust's engine. Do not use `dash-mpd` itself: it brings its own HTTP stack, starts external programs to mux, and contains decryption support that does not belong in this product.
- **Permissions:** none.
- **Main trap:** timelines. Audio and video can start at different times, so honour `tfdt`, edit lists and `presentationTimeOffset`, or the result is out of sync.
- **Test:** on the developer PC only, compare with ffprobe: duration, sample count, first and last timestamp per track; seek to 10 points; play in Windows Media Player, VLC and a browser.

### Step 5. yt-dlp helper (optional, in the app)
- **How:** a setting "Use yt-dlp if I have installed it" with a path, off by default. Thrust asks yt-dlp for JSON, shows the formats, and downloads plain HTTP, HLS and DASH results itself. Drop every format with `has_drm`.
- **Permissions:** none in the extension.
- **Main trap:** command line safety and cookies. See B4 for a safe call.
- **Test:** a fake `yt-dlp.exe` that prints saved JSON, hangs, prints 50 MB, exits 1, or returns a `file://` address.

### Step 6. Stores
- **How:** sign a Firefox build through AMO, then Edge, then Chrome. "Load unpacked" keeps working for Chromium meanwhile.
- **Build:** fixed YouTube block list, code as written (not minified), and plain privacy text saying cookies and links go only to the Thrust app on the same PC.
- **Main trap:** each store can give the extension another ID. `allowed_origins` and `started_by_browser()` must accept a list, not one constant.
- **Test:** a clean Windows user account, following only the instructions written for the reviewer.

---

## PART B. Facts per question

### B1. Finding media in a page (Manifest V3)

| Signal | Good for | Misses |
|---|---|---|
| `webRequest` with response headers | Nearly everything the page loads: URL, type, size, tab, frame, initiator | Response **body**; memory-cache hits; which qualities a playlist offers |
| `<video>`, `<audio>`, `<source>`, `<track>` | Plain files, subtitle labels, which player is visible | `blob:` sources, players created later, frames without the script, closed shadow roots |
| Performance entries | Files loaded **before** the extension looked; good for a scan on demand | 250 entries by default; type and sizes empty cross-origin without `Timing-Allow-Origin`; no headers |
| MAIN-world hook of fetch/XHR | The playlist text the player really received | Requests made in workers. It is visible to the page, can break pages, and invites review questions |
| Firefox `filterResponseData` | Body without touching the page | Firefox only |

On a `blob:` / MediaSource page the element says nothing useful, but the playlist and segments still pass through `webRequest`. So the request log, not the element, is the main signal. [I, matches what all three projects below do]

Verified points:
- Watching with `webRequest` needs the permission plus access to the URL **and** its initiator. Blocking is gone for ordinary Chrome MV3 extensions. "Requests that are answered from the in-memory cache are invisible to the web request API." [V](https://developer.chrome.com/docs/extensions/reference/api/webRequest)
- Firefox keeps blocking webRequest in MV3. [V, Mozilla 2024](https://blog.mozilla.org/addons/2024/03/13/manifest-v3-manifest-v2-march-2024-update/) `filterResponseData` needs `webRequestBlocking` and, in MV3, `webRequestFilterResponse`. [V](https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/API/webRequest/filterResponseData)
- Scripts in the `MAIN` world: Chrome 95 (registered: 102), Firefox 128. [V](https://github.com/mdn/browser-compat-data/blob/main/webextensions/api/scripting.json)
- `PerformanceResourceTiming.contentType`: Chrome 148, Firefox 129, not Safari. [V](https://github.com/mdn/browser-compat-data/blob/main/api/PerformanceResourceTiming.json) Buffer of 250 and cross-origin limits: [V](https://developer.mozilla.org/en-US/docs/Web/API/Performance_API/Resource_timing)

**What open-source extensions do today**
- **hls-downloader** (MIT, active): `webRequest.onCompleted`, types `xmlhttprequest` and `media`, only 2xx, checks URL and content-type, stores tab title and playlist address. It ignores segments entirely. It has a block list (tiktok.com, douyin.com). [C](https://github.com/puemos/hls-downloader/blob/HEAD/src/background/src/listeners/addPlaylistListener.ts)
- **cat-catch** (GPL-3.0, active): `onSendHeaders` + `onResponseStarted`; decides by file ending, then content-type, then `Content-Disposition`, and accepts every request of type `media`. Some requests (for example from service workers) arrive with `tabId` -1, so it guesses the tab from the initiator. An optional "deep search" wraps `JSON.parse`, Worker and others and also collects things that look like keys. [C](https://github.com/xifangczy/cat-catch/blob/HEAD/js/background.js) **Do not copy the key collecting.**
- **XDM** (GPL-3.0, active): `onSendHeaders` + `onHeadersReceived`, GET and 2xx only. `resourceType` `media` means the element loaded a whole file, `xmlhttprequest` means script-fed segments. Holds an HLS response up to 1.5 s to attach the playlist text from a small MAIN-world hook. [C](https://github.com/subhra74/xdm/blob/HEAD/browser-extension/chrome-extension/request-watcher.js)
- GPL-3.0 code must not be copied into Thrust unless Thrust takes that licence. Ideas are fine. [I]

**Recommended grouping rules [I]**
1. The **manifest is the entry**. Never list `.ts`, `.m4s`, `video/mp2t`, or anything that a known manifest lists.
2. Recognise a manifest by type (`application/vnd.apple.mpegurl`, `application/x-mpegurl`, `audio/mpegurl`, `application/dash+xml`) or a path ending in `.m3u8` / `.mpd`. Servers often send wrong types, so let the app confirm: the text starts with `#EXTM3U`, or the XML root is `MPD`.
3. A master playlist owns its children. When a media playlist appears that a known master lists, fold it in. The app parses and answers with the child addresses, so the extension stays simple.
4. Group key: tab + frame + manifest address without the fragment. Keep the full query, because signatures live there. Remember the page address too, so a single-page site that changes video starts a new group.
5. Plain files: ignore range-like parameters in the key. Join 206 answers and take the total from `Content-Range`.
6. Segments seen but no manifest: show one quiet line, "A video is playing here, but its list was not seen. Reload the page." Do not offer 300 segments.
7. Hide tiny files (for example video under 200 KB), with a setting to show them.

**Name [I]:** for plain files a useful `Content-Disposition` or file name; otherwise the page's `og:title` or JSON-LD `VideoObject.name`; otherwise the tab title without the site suffix. Add the quality: `Title (1080p).mp4`. Take the title when the request is seen, not at the click. `index`, `master`, `playlist`, `videoplayback` are never names.

### B2. "Grab all links on this page"

Verified:
- `activeTab` gives temporary access after a user gesture, for as long as the user stays on that site in that tab. [V](https://developer.chrome.com/docs/extensions/develop/concepts/activeTab) In Chrome it also allows watching requests to the main-frame origin; in Firefox it does not. [V](https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/Chrome_incompatibilities)
- XDM's collector reads links, `srcset` (largest only), lazy attributes (`data-src` and others), CSS backgrounds, posters, `og:` tags, shadow roots and performance entries, in slices of 8 ms, at most 10,000 items. It can read only the selected part of the page. [C](https://github.com/subhra74/xdm/blob/HEAD/browser-extension/chrome-extension/collector.js)
- Its groups: images, video, audio, documents, archives, programs, fonts, other. Filters: text, wildcard or regular expression. Scripts and style sheets never appear; API calls and segments are hidden as noise. [C](https://github.com/subhra74/xdm/blob/HEAD/browser-extension/chrome-extension/classify.js)
- HEAD should give the same headers as GET, but a server MAY leave out headers known only while making the content. [V, RFC 9110 section 9.3.2](https://www.rfc-editor.org/rfc/rfc9110.html#section-9.3.2)

Recommended [I]:
- Filters: type groups, ending, text or wildcard, same site only, selection only, minimum size, hide duplicates, "select all shown".
- Resolve with `new URL(href, document.baseURI)`, drop the fragment, accept only http(s). Keep the `download` attribute and link text as name hints.
- Links without endings: list them under "unknown", do not guess. After the user selects, the **app** asks for the headers with few connections (for example 4 in total, 2 per host) and shows real name and size.
- For that check use a GET with `Range: bytes=0-0`, or a GET dropped after the headers. Treat 405, 403, 501 or a missing size on HEAD as "unknown", not "dead".
- Never check all links automatically. Some links act when visited (sign out, delete, one-time tokens). Check only what the user picked.
- Redirects: show the original link, use the final address for name and size, and drop cookies when the host changes.
- Lazy loading: read the lazy attributes and say "scroll down to find more". Do not scroll by script.

### B3. HLS and DASH

#### HLS: what must be built for complete (VOD) streams
From [RFC 8216](https://www.rfc-editor.org/rfc/rfc8216.txt) **[V]** unless marked:
- **Master playlist:** `EXT-X-STREAM-INF` variants and `EXT-X-MEDIA` renditions (audio, subtitles). An audio rendition with a URI is a separate stream; without one it is inside the video. [I, standard knowledge]
- **Addresses** are relative to the playlist. Use the final address after redirects.
- **`EXT-X-KEY` METHOD=AES-128:** the whole segment is AES-128-CBC with PKCS7 padding, restarted at each segment. The IV is the attribute, or the media sequence number in big-endian, padded to 16 bytes. The key file is 16 bytes. The tag also covers later `EXT-X-MAP` sections, and then the IV attribute is required.
- **`EXT-X-MAP`:** the init section, required for fMP4. It can be a byte range and can change in the middle.
- **`EXT-X-BYTERANGE`:** length and optional offset. Without an offset it continues after the previous range of the same resource. [I for the second half]
- **`EXT-X-DISCONTINUITY`:** format, tracks or timestamps may change here.
- **`EXT-X-ENDLIST`:** the list is complete. Without it, reload and de-duplicate by media sequence number.
- **Packed audio** (AAC, MP3, AC-3) has no init section and starts with an ID3 time tag.
- **WebVTT** segments each have a header and may have `X-TIMESTAMP-MAP`. They must be merged with time correction, not simply joined.

RFC 8216 is from 2017. The second edition is still an Internet-Draft, revision 22 (May 2026), protocol version 13. [V](https://datatracker.ietf.org/doc/draft-pantos-hls-rfc8216bis/) It adds optional `AES-256-GCM` and `SAMPLE-AES-CTR`, plus `EXT-X-DEFINE`, `EXT-X-GAP`, partial segments and `EXT-X-SKIP`. For Thrust: support `DEFINE`, treat `GAP` as a missing segment, ignore partial segments, never ask for delta updates, and answer "not supported" to any unknown METHOD.

Live: offer "record from now" later as a separate mode. Complete videos first.

#### DASH: what must be built
- Addressing forms: `SegmentBase@indexRange`, `SegmentTimeline`, `SegmentTemplate@duration`, `SegmentTemplate@index`, `SegmentList`. [V, list in dash-mpd](https://github.com/emarsden/dash-mpd-rs#readme)
- Template variables `$RepresentationID$`, `$Number$`, `$Time$`, `$Bandwidth$`, with widths such as `%05d`. `BaseURL` joins at MPD, Period, AdaptationSet and Representation level; attributes are inherited downward. [I: ISO/IEC 23009-1 is not free and I did not read it]
- `SegmentBase` is simply one file with an index: hand it to the normal multi-connection engine. The easiest and fastest case. [I]
- Audio and video are usually separate, so DASH nearly always needs joining.
- `type="dynamic"` is live. The Rust `dash-mpd` crate says it cannot really do it, because it has no clock handling. [V](https://github.com/emarsden/dash-mpd-rs#readme) Refuse at first.
- Several Periods often mean inserted ads or codec changes. Join only if the init data matches. [I]

#### DRM: recognise and refuse
- HLS signs: `KEYFORMAT="com.apple.streamingkeydelivery"`, a URI starting with `skd://`, `com.microsoft.playready`, `#EXT-X-FAXS-CM`, also inside `EXT-X-SESSION-KEY`. yt-dlp uses this list, and its own HLS downloader refuses every METHOD other than NONE or AES-128. [C](https://github.com/yt-dlp/yt-dlp/blob/HEAD/yt_dlp/downloader/hls.py) Add Widevine's `urn:uuid:edef8ba9-...`. [I]
- DASH: yt-dlp marks any AdaptationSet or Representation with a `ContentProtection` element as DRM. [C](https://github.com/yt-dlp/yt-dlp/blob/HEAD/yt_dlp/extractor/common.py)
- System IDs: Widevine `edef8ba9-79d6-4ace-a3c8-27dcd51d21ed`, PlayReady `9a04f079-9840-4286-ab92-e65be0885f95`, FairPlay `94ce86fb-07ff-4f43-adb8-93d2fa968ca2`. [V, DASH-IF](https://dashif.org/identifiers/content_protection/)
- Last safety net in the files: `pssh` boxes, or sample entries `encv` / `enca`. [I]
- Simple rule for Thrust: allow METHOD NONE, or AES-128 with KEYFORMAT absent or `identity`. Refuse all else, also `SAMPLE-AES` with a plain key, so the line stays clear.
- If the key server answers 401 or 403, stop. Do not look for keys elsewhere.
- Wording: "This video is protected by its provider (DRM). Thrust does not download protected videos." Show it in the popup entry instead of hiding the entry.

#### Can segments be joined without ffmpeg?
- **MPEG-TS:** yes for clean streams. Every segment has its own PAT and PMT (or a MAP), so decrypted segments written one after another form one `.ts`. [V for the PAT/PMT rule, RFC 8216 3.2; I for playback] Timestamp jumps at discontinuities can break duration and seeking.
- **fMP4:** yes, if the init section stays the same: init once, then all segments in order. The result is a fragmented MP4. [V for the structure, RFC 8216 3.3; I for playback] Some editors and older players show a wrong length or seek badly.
- **Packed AAC:** usually plays after removing the ID3 tags. [I]
- **Changed init section:** plain joining is wrong. Split into parts, or remux after checking that codecs match.
- **Sources disagree:** the [ffmpeg FAQ](https://ffmpeg.org/faq.html) names only MPEG-1, MPEG-2 PS and DV as formats that can be joined by plain copying and does not name TS there. yt-dlp still writes HLS fragments one after another, with repair steps afterwards (AAC, timestamps, duration, duplicated `moov`). [C](https://github.com/yt-dlp/yt-dlp/blob/HEAD/yt_dlp/postprocessor/ffmpeg.py)

**Remuxing is really needed when:** audio and video are separate; the user wants `.mp4` from TS; the init section changes; there are time jumps; or good seeking matters. Remuxing copies samples and loses no quality.

#### Rust crates (crates.io and repositories, read 18 December 2026) [V]

| Crate | Version | Last release | Licence | Judgement |
|---|---|---|---|---|
| `m3u8-rs` | 6.0.1 | 2026-07-30 | MIT | Most used. Small. Good, with the traps above |
| `hls_m3u8` | 0.7.0 | 2026-05-06 | MIT or Apache-2.0 | Alternative parser |
| `quick-m3u8` | 0.8.0 | 2026-02-17 | Unlicense | Alternative parser |
| `dash-mpd-core` | 0.1.0 | 2026-10-04 | MIT | MPD parser only. New, by the author of dash-mpd |
| `dash-mpd` | 0.21.0 | 2026-10-04 | MIT | Full downloader, muxes with external programs, has decryption. Not for us |
| `shiguredo_mp4` | 2026.5.0 (pre-release 2026.6.0 on 2026-11-25) | 2026-08-28 | Apache-2.0 | **First choice** for MP4/fMP4. No dependencies. AAC, Opus, FLAC, H.264, H.265, VP8/9, AV1. AC-3 not listed. Docs in Japanese. Needs Rust 1.93 |
| `mp4-atom` | 0.17.1 | 2026-11-04 | MIT or Apache-2.0 | Box reader/writer, if we write the muxer ourselves |
| `muxide` | 0.5.0 | 2026-10-19 | MIT or Apache-2.0 | MP4 writer for encoders. Takes raw frames, less direct for remuxing |
| `mpeg2ts` | 0.6.1 | 2026-08-11 | MIT | TS reader/writer, no dependencies |
| `transmux` | 0.35.1 | 2026-12-17 | MIT or Apache-2.0 | Does TS/fMP4 to MP4 directly, but first released July 2026, 56 versions since, very large, needs Rust 1.95. Watch it, do not depend on it yet |
| `ts2mp4` | 0.4.0 | 2026-09-11 | MIT | H.264 + AAC only; the interface takes whole files in memory. Reference only |
| `mp4` | 0.14.0 | 2023-08-01 | MIT | No release for three years. Avoid |
| `aes` / `cbc` | 0.9.4 / 0.2.1 | 2026-11-02 / 2026-05-20 | MIT or Apache-2.0 | For AES-128. `aws-lc-rs` is already in the tree through rustls and may do it without new crates [I] |
| `vsd` | 0.5.0 | 2026-06-02 | MIT or Apache-2.0 | Whole stream downloader; 97 downloads of the crate in 90 days |
| `ffmpeg-sidecar` | 2.7.1 | 2026-11-27 | MIT | Only if an external ffmpeg is wanted |

This PC has Rust 1.100.1; the project says `rust-version = "1.89"`, so `shiguredo_mp4` means raising that number.

### B4. Sites that hide or scramble their links

**Is a user-installed yt-dlp the sensible route? Yes, as an option in the app.**
- Sites change constantly; yt-dlp released on 6 and 12 December 2026. [V](https://github.com/yt-dlp/yt-dlp/releases) Thrust cannot follow that in its own releases.
- For YouTube it now also needs a JavaScript program: Deno 2.3+ (default), Node 22+, or QuickJS. [V](https://github.com/yt-dlp/yt-dlp/wiki/EJS) So it is not one small file.

**What others do**
- Persepolis (GPL-3.0) credits yt-dlp and ffmpeg and offers video downloads from YouTube and others. [V](https://github.com/persepolisdm/persepolis#readme)
- XDM 9 has its own HLS/DASH code, its README does not mention yt-dlp, and its extension blocks YouTube. [V/C]
- Gopeed has JavaScript extensions and a WebAssembly ffmpeg for joining. [V](https://github.com/GopeedLab/gopeed#readme)
- Video DownloadHelper's companion app `vdhcoapp` is archived on GitHub (GPL-2.0). [V](https://github.com/aclap-dev/vdhcoapp) I did not find out why.
- I found no technical source for how IDM and DAM do it.

**Licence [V](https://github.com/yt-dlp/yt-dlp#licensing):** the source code is Unlicense; the Windows `.exe` files contain GPLv3+ code and the combined work is GPLv3+. Starting a program the user installed does not mix code. [I] Shipping the `.exe` with Thrust brings GPL duties, so do not bundle it. The Rust crate named `yt-dlp` is GPL-3.0-only: do not link it.

**Output:** `-J` prints one JSON text per address, `-j` one per video. Useful fields: `formats[].url`, `protocol`, `ext`, `vcodec`, `acodec`, `height`, `tbr`, `filesize`, `http_headers`, `has_drm`, `fragments`. [V](https://github.com/yt-dlp/yt-dlp/blob/HEAD/yt_dlp/extractor/common.py)

**Suggested call [I; most options checked in the README, the whole line not run]:**
```
yt-dlp --ignore-config --no-plugin-dirs --no-exec --no-playlist
       --config-locations -  -J -- <address>
```
- Start it directly with an argument list, never through `cmd`. Check that the address is http(s). Put `--` before it. Use an empty working folder, a time limit and an output limit. Put it in a job object so "cancel" also ends its children.
- Cookies: by default send none. `--cookies FILE` reads a file **and writes the cookies back**, which breaks "cookies never on disk". A header given as an argument is visible to other programs. `--config-locations -` reads options from standard input and avoids both. Since 2023.07.06 yt-dlp limits such a Cookie header to the domain of the input address. [V](https://github.com/yt-dlp/yt-dlp/security/advisories/GHSA-v8mc-9377-rwjj) Ask the user per site. Do not use `--cookies-from-browser`.

**Risks**
- Security: several high advisories in 2026, among them code execution through a hostile stream list when aria2c is used, fixed in 2026.06.09. [V](https://github.com/yt-dlp/yt-dlp/security/advisories/GHSA-vx4q-3cr2-7cg2) One dated 2026-07-04 concerns `--write-link`. Read `--version`, warn if it is old, refuse anything before 2026.06.09, and never use `--exec`, aria2c or `--write-link`.
- Addresses expire and may be tied to the IP or headers. Ask again on 403, and continue only if size and validator still match. [I]
- Some formats can only be fetched by yt-dlp itself. Say so instead of producing a broken file. [I]
- YouTube's terms forbid downloading except where the service, the rights holder or the law allows it. [V, the version served here is dated 5 January 2022](https://www.youtube.com/static?template=terms) Do not advertise YouTube. The store extension must not lead there.

### B5. Store rules

#### Chrome Web Store
- "Do not encourage, facilitate, or enable the unauthorized access, download, or streaming of copyrighted content or media." Also no bypassing of paywalls or logins. [V, Malicious and Prohibited Products](https://developer.chrome.com/docs/webstore/program-policies/policies)
- Codes **Blue Zinc, Blue Copper, Blue Lithium, Blue Magnesium** cover this; the listed reasons name YouTube. [V](https://developer.chrome.com/docs/webstore/troubleshooting) The policy page itself does not say "YouTube"; the guide does.
- **Purple Potassium:** permissions not used or wider than needed. [V, same guide]
- **Yellow Lithium / Minimum Functionality:** an extension that only starts another app is not allowed. [V] Thrust's should do visible work of its own: list, filters, rules, status. [I]
- **Red Titanium:** no obfuscated code. Minified is allowed, but the review page asks to consider "submitting your code as authored". [V](https://developer.chrome.com/docs/webstore/review-process)
- **Blue Argon:** no remote code. Remote settings are allowed as data if all logic is in the package. [V]
- **Single purpose:** "send downloads and media from the browser to Thrust" is one purpose. Do not put torrent search into the extension. [I]
- Review takes a few days for most, up to a few weeks. Broad host permissions, `cookies`, `webRequest` and `downloads` can make it longer. [V, review page]
- Since **1 August 2026** data use must be strictly necessary and **all** collection prominently disclosed. [V](https://developer.chrome.com/blog/cws-policy-updates-2026) Disclose that cookies and addresses go to a local app. [I]
- I found no separate ban on native messaging. It shows the warning "Communicate with cooperating native applications". [V](https://developer.chrome.com/docs/extensions/reference/permissions-list)

#### Edge Add-ons ([policies](https://learn.microsoft.com/en-us/legal/microsoft-edge/extensions/developer-policies), updated 2026-08-13) [V]
- 2.8: must not "provide, encourage, or enable the unauthorized access, download, or streaming of copyrighted content or media"; no paywall or login bypass. YouTube is not named.
- 1.2.3: may depend on other software, but the description must say so clearly.
- 1.6: only needed permissions, no "future proofing". 1.1.7: no obfuscation.
- 1.1.2: must not reference other browsers. So the Edge listing must not say "works with Chrome".
- 1.3: must be testable, with steps. Give reviewers the Thrust installer and a test page.
- 1.5: privacy policy needed, written mainly about Edge.

#### Firefox AMO ([policies](https://extensionworkshop.com/documentation/publish/add-on-policies/), updated 2026-12-01) [V]
- "If the add-on uses native messaging, the Add-on Policies (including those related to user consent and control) apply to any data sent to the native application as well."
- Only needed permissions; no remote code. Minified code is allowed if you hand in the source; obfuscated code is not.
- Data from private windows must not be stored.
- The "implicit consent" path excludes cookies, so cookies need explicit consent.
- The same rules cover self-distributed add-ons.
- I found no sentence on video downloading or YouTube. The [Acceptable Use Policy](https://www.mozilla.org/en-US/about/legal/acceptable-use/) forbids violating copyright.

**Most likely reasons for rejection, in order [I]:** YouTube support; words or pictures like "download any video from any site"; unused permissions; unclear data use; the reviewer could not test without the app; it looks like a mere launcher.

### B6. Firefox and other browsers

| Topic | Chrome, Edge, Brave | Firefox |
|---|---|---|
| Background | `service_worker` | `scripts` (event page); `service_worker` not supported. Both keys may be present from Chrome 121 and Firefox 121 [V](https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/manifest.json/background). Thrust's `minimum_chrome_version` is 120: raise it or use two manifests |
| ID | `key` in manifest | `browser_specific_settings.gecko.id` |
| Data consent | form in the store | `data_collection_permissions` required for extensions new since 3 November 2025; needs Firefox 140+ [V](https://extensionworkshop.com/documentation/develop/firefox-builtin-data-consent/) |
| Host access | granted at install, user can limit | shown and granted at install from 127, before that not granted; the user can revoke it [V](https://extensionworkshop.com/documentation/develop/manifest-v3-migration-guide/). Check with `permissions.contains` |
| `downloads.onDeterminingFilename` | yes | not in the compatibility list |
| `DownloadItem.finalUrl` | yes | absent [C] |
| `danger` | real values | always `"safe"` [V](https://github.com/mdn/browser-compat-data/blob/main/webextensions/api/downloads.json) |
| `fileSize` | size | -1 until finished [C] |
| `totalBytes` | size when known | -1 until progress is known [C]. Gopeed's comment says `onCreated` cannot get the size |
| Paused download | `in_progress` + `paused` | `state: "interrupted"`, `paused: true` [C]. So in `handOver()`, if `cancel` fails, the last check would erase the entry of a merely paused download |
| Cookies | partitioned by `partitionKey` | also containers: `storeId` |
| `incognito: not_allowed` | yes | yes, 67+ [V] |
| Child processes of the app | - | killed unless started with `CREATE_BREAKAWAY_FROM_JOB` [V](https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/Native_messaging) |
| Arguments to the app | origin, then window handle | manifest path, then add-on ID [V, same page] |

For `data_collection_permissions` I suggest `browsingActivity`, `websiteContent` and `authenticationInfo` as required. Mozilla's table puts embedded cookies under `websiteContent`; `authenticationInfo` is the careful addition, because sign-in cookies are sent. [I]

**Native host on Windows [V](https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/Native_manifests):** `HKCU\SOFTWARE\Mozilla\NativeMessagingHosts\<name>` (or HKLM), default value = full path of the JSON. The field `allowed_extensions` holds add-on IDs. Linux: `~/.mozilla/native-messaging-hosts/`. macOS: `~/Library/Application Support/Mozilla/NativeMessagingHosts/`. Use a separate JSON file for Firefox.

**Message sizes:** app to browser 1 MB everywhere. Browser to app: Chrome says 64 MiB, Edge and MDN say 4 GB. Thrust's own limit (256 KiB) is far lower.

**Signing [V](https://extensionworkshop.com/documentation/publish/signing-and-distribution-overview/):** release and beta Firefox install only add-ons signed by Mozilla. Self-distribution ("unlisted") is possible and is also signed by Mozilla. Unsigned works only in Developer Edition, Nightly and ESR after changing a preference. So "load this folder", as in Chrome, is not a lasting option for normal Firefox users.

**Edge detail [V](https://learn.microsoft.com/en-us/microsoft-edge/extensions-chromium/developer-guide/native-messaging):** Edge uses the first registry place it finds (Edge, then Chromium, then Chrome), so one host file must list the IDs of both stores.

**Other browsers**
- **Vivaldi and Brave:** feasible. KeePassXC registers both on Windows through the Google Chrome key. [C](https://github.com/keepassxreboot/keepassxc/blob/develop/src/browser/NativeMessageInstaller.cpp) Thrust already writes that key.
- **Opera:** probable. Forum users report that it reads the Chrome key, and another doubts it. [seen only in search results](https://forums.opera.com/post/231401) Test it. It has its own store.
- **Arc:** Chromium based, so likely the same, but I found no source for Windows. Untested.
- **Safari:** not with this design. It has no `downloads` API [V](https://github.com/mdn/browser-compat-data/blob/main/webextensions/api/downloads.json), and native messages go only to the Mac app that contains the extension [I, Apple's page did not load]. It would be a separate project.

### B7. Legal and fairness line (facts, not legal advice)
US law (17 U.S.C. 1201) forbids bypassing a technical measure that controls access to a work, and separately forbids offering tools made for that; decrypting an encrypted work without permission counts as bypassing. [V](https://www.law.cornell.edu/uscode/text/17/1201) The EU has similar rules (Directive 2001/29/EC, article 6), and rules on private copies differ by country. [I, not opened] The Chrome and Edge stores forbid helping with unauthorised copying, Mozilla forbids violating copyright, and site terms such as YouTube's can forbid downloading even without DRM. So the product should: save what the page already sends to this user; refuse DRM clearly; never collect keys, bypass logins or paywalls, or imitate licence requests; stop on 401, 403 and 429 instead of working around them; keep few connections per server, also for segments; send cookies only to their own host; and never advertise specific sites or "any video". No source I read settles how ordinary AES-128 HLS is judged legally; using only keys that the playlist itself publishes is a careful technical line, not a legal finding.

---

## PART C. Not verified, worth checking
- No real stream was downloaded, joined or played. The joining claims need a real test with the planned test server and several players.
- How `shiguredo_mp4` handles odd real-world files (HE-AAC, missing `tfdt`, open groups of pictures).
- Firefox pause, resume and cancel on servers without ranges. If resume fails there, "nothing is lost" no longer holds. Test before release.
- Opera and Arc on Windows.
- How reviewers treat an all-sites extension with `cookies` today. Optional sites would be easier to defend, at the cost of comfort.
