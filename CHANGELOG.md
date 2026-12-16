# Changelog

## Unreleased

## 0.1.51 — 2026-12-16

- Gemini and Gemma requests may take up to three minutes instead of 30 seconds; larger models such as Gemma 4 31B often need longer than 30 seconds on the free tier.
- A request that runs out of time now says so ("The service took too long to answer.") instead of reporting a network failure.

## 0.1.50 — 2026-12-16

- Google Cloud Translation and Gemini: when Google answers that the service is briefly overloaded (HTTP 500, 502, 503 or 504), the app waits two seconds and asks once more before showing an error.

## 0.1.49 — 2026-12-16

- Gemini answers a translation as a first line with the language code and the translation below, instead of a JSON object. Line breaks and quotes in the text can no longer break the answer; JSON and plain answers are still accepted.
- `DEEPL_CLIENT_DEBUG=1` prints each service response (status and the first 4,000 characters) to the terminal, to diagnose "Unexpected response from the service."

## 0.1.48 — 2026-12-16

- New services: Google Cloud Translation (Basic, v2) and Google Gemini, each with its own API key in the credential store.
- Text translation, Write and documents have separate service settings. Write runs on DeepL or Gemini, documents on DeepL or Google Cloud Translation. Until chosen, both follow the text service where it supports them.
- Gemini translates and rewrites by instruction, up to 15,000 characters per request, and reports the detected language for the automatic fallback target. The model name is a setting (default `gemini-3.5-flash-lite`).
- Google Cloud Translation sends long texts in pieces of up to 5,000 characters and documents in batches within Google's request limits.
- Clear messages for invalid keys, a disabled API or billing, exhausted quota, unknown Gemini models and blocked texts. No new dependencies.

## 0.1.47 — 2026-12-15

- Linux: the tray icon talks to the desktop's tray directly (StatusNotifierItem through D-Bus) instead of through AppIndicator. Hovering it now shows "DeepL Client" with the version and connection, as on Windows. A left click still opens the main window, now without the D-Bus message filter the app needed for it.

## 0.1.46 — 2026-12-15

- The app menu shows the installed version below the connection badge, and the tray tooltip names it too.

## 0.1.45 — 2026-12-15

- Linux AppImage: documents and links open in the system's programs again on distributions with newer libraries (such as Okular on CachyOS). The AppImage's library and plugin paths are no longer passed on to `xdg-open` and the programs it starts.

## 0.1.44 — 2026-12-15

- PDF: a bold or italic name keeps its style when the translation spells it in another script or with another ending (Teutschland → Теучланд, Azerbejdżan → Azerbejdżanie). Of several equally likely places, the first is styled.
- PDF: list bullets stay as they are in the original, and every list item is set as a paragraph of its own instead of running into the next item.
- PDF: smaller parts of a line, such as ranks "(3.)" and footnote marks, keep their smaller size.

## 0.1.43 — 2026-12-15

- The API key store uses keyring-core with the Windows and Secret Service store crates, replacing keyring 3, which gets no further releases. Saved keys stay readable: both stores keep the entry naming and encoding of keyring 3. On Linux the key now travels encrypted over D-Bus.

## 0.1.42 — 2026-12-14

- Dependencies updated to their current versions (about 130 packages), including the open dependency updates for ureq 3.6.0, pdfium-render 0.9.7, rustls 0.23.49 and chrono 0.4.46.
- Tauri 2.13.1 with the GTK 0.19 bindings. This brings GLib 0.22, which contains the fix for RUSTSEC-2024-0429, so the vendored GLib 0.18.5 backport and its checks are removed. The unmaintained proc-macro-error is gone with it.
- reqwest 0.13, which uses the system certificate store and aws-lc-rs by default.
- Not updated: keyring stays on 3.x. Version 4 replaces the credential store interface; moving the saved API key needs testing on real Windows and Linux key stores.

## 0.1.41 — 2026-12-14

- Editor: when a text was already in the target language and was translated into another language instead, the target button above the result now names that language, as Quick Assist already did. Before, it kept showing the chosen target while the result was in another language.

## 0.1.40 — 2026-12-14

- No change to the app. The build pipeline builds every commit once instead of three times, and a release reuses the tested binaries of its commit, so releases arrive much sooner.

## 0.1.39 — 2026-12-14

- Translator with automatic detection: a text that is already written in the target language is no longer “translated” into itself. It is translated into another language instead: the interface language, else English, else German. The status line names it (“German detected · translated into English”), and read-aloud and word lookup use that language. The chosen target language stays as it is.

## 0.1.38 — 2026-12-13

- Four texts that stayed German in every interface language are translated: the “Cancel” button of the files view, the labels “Source language” and “Target language” for screen readers, and the message for screenshots with more than 5,000 characters. The locale check now fails when a page text or a message key has no translation.

## 0.1.37 — 2026-12-13

- Files view: after saving, “Open original file” and “Open translated file” open both documents in their default application. The original is opened from a private temporary copy, because the app only receives its content, not its location.
- Files view: after a finished translation, choosing another language offers “Translate document” again, so the same file can be translated into several languages without selecting it again.
- Files view: a new progress bar shows the share of translated texts once the document has been read, and runs while that is not known yet.

## 0.1.36 — 2026-12-13

- The font fit of longer Word translations no longer falls short for moderately longer languages (Italian): font sizes are rounded down instead of to the nearest half-point, where a small shrink was lost entirely, and the fit keeps 5 % spare room for table cells and columns that wrap earlier than running text.

## 0.1.35 — 2026-12-13

- Word documents keep their length when the translation is longer than the source: instead of letting the text run over (which pushed text past page breaks and left nearly empty pages), characters are narrowed to at most 90 % and the font is made a little smaller for the whole document, through the document defaults and styles. Documents whose translation is not longer stay untouched.

## 0.1.34 — 2026-12-13

- PDF table cells stay apart: text is no longer joined across a thin vertical line (a cell border). Before, a label and its value could become one line, so the value took the bold style of the label and ran into its cell.
- Colored symbols and numbers inside a PDF paragraph (a red arrow in front of a value) keep their color and font when they occur once in the translation.

## 0.1.33 — 2026-12-13

- The document limits (300,000 characters, 10,000 text sections) count a repeated text once, as it is sent once. Since 0.1.32 link texts counted on top of their paragraphs, so link-heavy PDFs hit the limit early.
- One TLS crypto library instead of two: everything uses aws-lc-rs (which supports post-quantum key exchange); ring is no longer linked.
- HTTPS requests trust the certificate store of the operating system instead of a bundled certificate list, like the speech connection already did.
- Updated five dependency versions that were yanked upstream (serde, serde_core, serde_derive, pin-project-lite, async-executor).
- The PDF engine is unpacked without forcing a disk sync.

## 0.1.32 — 2026-12-12

- Links in translated PDF paragraphs follow their words: the clickable area moves to the translated link text and the link underline is drawn below it again, instead of staying over other words and losing the underline. Link texts are translated with the rest to find them in the paragraph; a link that is not found stays where it was.
- A link whose text now wraps over more lines than before is clickable on its widest parts only.

## 0.1.31 — 2026-12-12

- Japanese and Chinese PDF translations break lines between characters also when the paragraph contains a Latin name with spaces; before, such paragraphs shrank to the minimum size and still ran past the margin. Closing punctuation stays with the character before it.
- Bold, italic and colored parts of PDF paragraphs are collected in the first pass and translated in batches with the rest, instead of one request per part.
- Styled parts are also found in paragraphs whose text contains a dotted capital İ.

## 0.1.30 — 2026-12-12

- Translated PDF paragraphs keep bold, italic and colored words. Each part of a paragraph in another font or color is also translated on its own and looked up in the paragraph's translation (or kept when it is a name); where it is found, it is set in its original font and color again. Where it is not found, the paragraph keeps one style as before.

## 0.1.29 — 2026-12-12

- Document translation no longer fails with “Invalid PDF translation.” when DeepL returns an empty text. The web backend sends short texts joined by line breaks; when DeepL merged two lines and left an empty one, a text came back empty. Such batches are now sent again text by text, and a text that still comes back empty keeps its original wording.

## 0.1.28 — 2026-12-12

- PDF translation works on whole paragraphs instead of single lines or glyph runs. Browser PDFs split sentences at links, bold words and font fallbacks, so pieces were translated without context and some stayed in the source language. Lines are now joined into paragraphs (also across footnote marks and justified spacing), translated as one text and set back over the original lines at one size, like a text editor, keeping every word.
- Link underlines under translated lines are removed, since the new text no longer matches them.

## 0.1.27 — 2026-12-12

- PDF translation no longer stops the whole document because of one page or one piece of text it cannot edit:
  - pages without editable text (a picture, a cover image, a scanned page) stay as they are instead of failing with “A PDF page contains only an image…”;
  - text that cannot be edited safely (symbol or icon fonts without a Unicode mapping, control characters, zero-size text) stays as it is instead of failing with “PDF text is not available as an editable text object.”
- Only a PDF without any translatable text still reports that scanned PDFs are not supported.

## 0.1.26 — 2026-12-12

- Windows: Ctrl+C+C no longer uses a system-wide low-level keyboard hook. The app now listens for clipboard changes (the official clipboard listener API) and triggers when another program writes the clipboard twice within the configured time while Ctrl is held. A global keyboard hook combined with clipboard access is a typical keylogger pattern and a likely reason for heuristic antivirus alerts.
- Several clipboard writes from one Ctrl+C, a held Ctrl+C (key repeat) and the app's own clipboard writes do not trigger.

## 0.1.25 — 2026-12-12

- PDF translation: since 0.1.24 the text-collecting pass checked unchanged browser-PDF lines against the replacement font. PDFs with characters that font lacks (for example Japanese browser PDFs) failed with “The local PDF font does not contain all characters of the target language.” Lines are now translated first, and only changed lines are rebuilt with the replacement font.
- Single and batched DeepL API requests share one request body, so they always use the same options.
- Removed the translation of an error message that no longer exists.

## 0.1.24 — 2026-12-12

- Document translation is much faster: the app first collects all texts and then sends them in batches. With the DeepL API that is up to 50 texts per request (the test page: about 6 requests instead of 265); in web mode several short lines share one 1,500-character request.
- A translation that is longer than the original no longer stops the whole document with “The translation cannot fit legibly into the original PDF text field.” The text is condensed to at most 75 % and then set in a smaller font; only in extreme cases does it run past its field.

## 0.1.23 — 2026-12-12

- Texts outside the web interface now follow the interface language: the save dialog title and file filter, the shortcut description in the KDE/GNOME shortcut settings, the title of the area selection window and the startup error dialog (which reads the language even from an otherwise invalid config).
- Errors in the area selection window are shown in the interface language instead of the raw backend text.

## 0.1.22 — 2026-12-12

- The backend now reports all errors and notices in English. The interface still shows them in the selected language, German included.
- About 100 backend messages had no translation and were shown in German in every interface language. They are now translated into all six languages (for example PDF, OCR, screenshot and file errors).
- Error translation in the interface also recognises messages with values, such as waiting times, voice names or file paths, and now works in the share dialog and the word lookup.

## 0.1.21 — 2026-12-11

- PDF translation: PDFs printed from Firefox or Chrome store every glyph as its own text object, so the app sent single letters to DeepL and the result stayed in the source language. Consecutive objects on the same line with the same font, size and colour are now merged into lines before translation (265 instead of 5,163 requests on the test page).
- Words with ligatures (ff, fi, fl) are no longer garbled.
- Pages with thousands of text objects are written much faster (test page: 3.6 s instead of more than 3 minutes).

## 0.1.20 — 2026-12-11

- “Open in editor” while a Quick Assist translation is still running: the editor sometimes stayed empty because its request was rejected with “Text processing is already in progress.” The second request now waits for the first one to finish and then runs.

## 0.1.19 — 2026-12-11

- Read aloud: the 5,000-character limit came from the app, not from Edge. Texts of up to 30,000 characters are now split at line or sentence ends into parts of at most 3,000 characters and read one after another without a break. Edge only limits the size of a single message (64 KiB).
- The time limit now applies per part; the audio limit is 32 MiB (about 90 minutes).

## 0.1.18 — 2026-12-11

- Web (experimental, trial): without a login, the free DeepL web translator accepts only 1,500 characters per request. Longer texts (up to 15,000 characters) are now split at line or sentence ends into parts of at most 1,500 characters, sent one after another with a 2-second pause and joined again. If the server rejects a part, the whole translation stops.
- Translated parts are cached, so editing a long text only resends the parts that changed.

## 0.1.17 — 2026-12-11

- “DeepL API Free” and “DeepL API Pro” are merged into one “DeepL API” option, matching DeepL’s current plans (Developer, Growth, Enterprise and the legacy Free/Pro plans).
- The app picks the server from the API key: keys ending in `:fx` use api-free.deepl.com, all others api.deepl.com. If the server rejects the key (403), the other server is tried once.
- Existing settings (`api_free`, `api_pro`) are migrated automatically.

## 0.1.16 — 2026-12-11

- Text length depends on the selected service. Web (experimental) keeps 5,000 characters per request. DeepL API Free and Pro accept up to 100,000 characters, limited by DeepL's 128 KiB request size, so very long texts with many non-Latin characters can hit the size limit earlier. The character counter shows the limit of the selected service.
- Clipboard, text selection and screenshot text accept up to 100,000 characters; history entries hold up to 1 MiB so long API translations are kept.

## 0.1.15 — 2026-12-11

- Quick Assist: choose the source language next to the target, with “Detect automatically” at the top. With automatic detection the button shows the detected language, for example “German detected → English”.
- More room for text: the slogan bar is gone, and the provider, hint, hotkey and privacy lines are merged into one status line below the editor. At 1140 × 760 the text fields grow from about 308 to 470 px. The Write action bar only appears in Write mode.
- Quick Assist: “Edit in DeepL” is now “Open in editor”, because it opens this app’s main window.
- Write: the writing style is chosen with the four style cards only; the duplicate dropdown is removed. The unused source-language button and swap arrow are hidden in Write mode.
- Images and Files: the language buttons show a chevron like in the editor.
- Consistent line icons in the menu, for Paste, the history search and favorites.
- History: the search field is always visible, and Favorites is a filter button in the history instead of a menu entry.
- Shortcuts in the editor: Ctrl+Shift+S swaps languages, Ctrl+Shift+C copies the result, Ctrl+L opens the target language. Tooltips show the shortcuts.

## 0.1.14 — 2026-12-11

- Set the window size of the editor and of Quick Assist in Settings (width × height in logical pixels). Changes apply immediately.
- Resizing a window by dragging its edge now saves that size, so both windows reopen at the size you left them, also after a restart. Maximized windows are not saved as the default size. The size is still limited to the screen.

## 0.1.13 — 2026-12-11

- Open Quick Assist about 12 % larger by default (630 × 384 instead of 560 × 340 logical pixels). The minimum size and a size changed during the session are unchanged.

## 0.1.12 — 2026-12-11

- Open the main window larger by default (1140 × 760 instead of 990 × 650 logical pixels), giving the text fields about 50 % more room. On small or heavily scaled screens the window is capped to 92 % of the usable monitor area.

## 0.1.11 — 2026-12-11

- Keep the text fields visible in small or scaled windows: at 150 % display scaling the editor collapsed to a single pixel. Compact spacing applies when the window is short, the fields always keep three lines, and the view scrolls instead of hiding them.
- Use one smaller editor font size (17 px instead of 18–23 px depending on width) and let Ctrl+mouse wheel scale the text of both fields continuously (60–250 %); Ctrl+0 resets. The setting is remembered.
- Start with default settings instead of failing when `config.toml` is invalid, for example after running an older version or a manual edit. The file is kept as `config.toml.broken` and a notice is shown.
- Reuse one HTTP client for the official DeepL API instead of opening a new TLS connection for every translation.

## 0.1.10 — 2026-12-09

- Fix three newly reported serde_json advisories that blocked the security checks ([RUSTSEC-2026-0649](https://rustsec.org/advisories/RUSTSEC-2026-0649.html), [RUSTSEC-2026-0650](https://rustsec.org/advisories/RUSTSEC-2026-0650.html), [RUSTSEC-2026-0659](https://rustsec.org/advisories/RUSTSEC-2026-0659.html)) by updating serde_json to 1.0.157.
- Use the aws-lc-rs TLS crypto provider for DeepL connections, as rustls 0.23.48 deprecates the ring provider; aws-lc-rs was already used for speech and adds post-quantum key exchange.
- Integrate dependency PRs #41–#47: actions/setup-node 7.2.0, windows and windows-sys 0.101 (adapting Windows OCR text conversion), rustls 0.23.48, http 1.6.0, zip 9.9.0 and brotli-decompressor 6.4.2.

## 0.1.9 — 2026-12-03

- Integrate dependency PRs #35–#40: toml 1.2.3 (with toml_parser 1.1.7), ashpd 0.14.3, anyhow 1.0.105, pdfium-render 0.9.6, zip 9.8.2 and brotli-decompressor 6.4.0.

## 0.1.8 — 2026-11-24

- Replace the application icon with the new "DS" logo for the Windows executable and the Linux AppImage.

## 0.1.7 — 2026-11-24

- Fix two newly reported dependency advisories that blocked the security checks: update url to 2.5.9 for [RUSTSEC-2026-0592](https://rustsec.org/advisories/RUSTSEC-2026-0592.html) (stack overflow in `Url::origin()` on nested `blob:` URLs) and cookie to 0.18.3 for [RUSTSEC-2026-0594](https://rustsec.org/advisories/RUSTSEC-2026-0594.html) (private cookie nonces could repeat after fork).
- Integrate dependency PRs #24–#31: zip 9.8.1, tauri 2.12.7, uuid 1.29.3, brotli-decompressor 6.3.2, ashpd 0.14.1, tauri-build 2.7.6, tauri-runtime 2.12.4 and async-compat 0.2.7, including their locked companion dependencies.

## 0.1.6 — 2026-11-17

- Integrate reviewed dependency PRs #19–#23: zip 9.5.1, uuid 1.29.2, ureq 3.5.2, brotli-decompressor 6.3.1 and toml 1.2.1.
- Retain the existing PDFium ABI, Linux portal features and dependency security policy while refreshing the locked dependency graph.
- Review the newly reported chrono maintenance advisory and track the exact transitive version with a maintenance-only allowance expiring on 2027-02-01; vulnerability and unsoundness findings still block builds.

## 0.1.5 — 2026-11-11

- Integrate dependency PRs #13–#18: zip 9.4.1, toml 1.2.0, brotli-decompressor 6.3.0, ureq 3.5.1, pdfium-render 0.9.5 and ashpd 0.14.0. Retain the explicit PDFium ABI and Linux portal features.
- Update rustix to 1.1.6 to fix RUSTSEC-2026-0486, discovered by the current advisory scan during integration.
- Remove three obsolete maintenance exceptions for D-Bus crates no longer in the dependency graph.
- Make two PDF-worker security test fixtures consume their input frame before replying, avoiding a pipe race while preserving the environment-isolation and descendant-cleanup assertions.

## 0.1.4

### Corrected build — 2026-11-03

- Rebuild the existing v0.1.4 release with the Linux Quick Assist layout fix. The version number remains unchanged; the binaries, tag target and SHA-256 checksums are updated together. Download the replacement files if you installed the earlier v0.1.4 build.
- Replace the combination of CSS zoom and oversized viewport dimensions with a viewport-sized layout in real CSS pixels. This fixes the title controls and action row being clipped with the WebKit runtime bundled in the AppImage.
- Start Quick Assist at 560 × 340 logical pixels while retaining its enforced 492 × 292 minimum and current-size behavior when reopening during the session.
- Add native packaged-runtime layout coverage and browser checks for control bounds and resize handling at 100%, 125%, 150% and 200% DPI.

### Dependency maintenance

- Update reviewed GitHub Actions and Rust dependencies; migrate Linux portal calls and keep WebSocket/TLS versions compatible across the application and speech client.

## 0.1.3

- Fix the Windows PDF-worker self-test to accept PDFium’s non-breaking-space mapping while still rejecting incorrect translation text.
- Localize the PDF text-fit error in all six interface languages without changing PDF layout handling.

- Add scheduled advisory scanning, verified dependency exceptions, pinned Actions and exact build tool versions; enable repository security alerts and secret protection.
- Mark Windows translated exports as untrusted before atomic publication; refuse destinations without origin metadata support.
- Move PDF parsing/rewriting into a resource-limited subprocess, keeping translation and credentials in the parent and enforcing cancellation, bounded IPC and cleanup.

- Preflight Office packages before translation: reject active/embedded payloads, unsafe relationships and ambiguous ZIP paths; retain ordinary links, images, page fields and bookmark links.
- Bound history loading and storage; preserve damaged or oversized originals in separate recovery files and continue startup with safe read-only fallback when recovery is unavailable.

- Restrict all Tauri commands to their required local windows; keep history and general settings inaccessible to Quick Assist and auxiliary windows.

- Backport the official GLib 0.18.5 string-variant iterator fix for RUSTSEC-2024-0429, preserving the GTK3/Tauri interfaces. Add optimized regression coverage and verify that the full dependency graph resolves to the reviewed patched source.

## 0.1.2

- Resize Quick Assist from every edge and corner. Windows resizing uses the same focus protection as dragging, so the overlay stays open during the gesture.
- Preserve the current Quick Assist size when reopening, with a minimum size that keeps its controls accessible.
- Show a placement-policy icon in the title bar, with localized tooltips and live settings updates.
- Use XWayland for KDE window placement when available, while preserving Wayland shortcuts, PRIMARY selection and screenshot portals.
- Reapply the selected placement after KDE maps the window, fixing centering after moving and reopening it.
- Read the real KDE pointer through a temporary compositor query and map output coordinates to XWayland, avoiding stale X11 pointer coordinates over native Wayland applications.
- Select the language-menu implementation using the actual window backend. Open above or below according to available space and mirror the search field toward Quick Assist.
- Add regression checks for all resize directions, placement indicators, native KDE positioning and compositor coordinate conversion.
