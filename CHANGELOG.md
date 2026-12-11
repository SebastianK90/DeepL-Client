# Changelog

## Unreleased

## 0.1.21 — 2026-12-11

- PDF-Übersetzung: PDFs aus Firefox oder Chrome („Drucken als PDF“) speichern jeden Buchstaben als eigenes Textobjekt. Die App schickte deshalb einzelne Buchstaben an DeepL, und das Ergebnis blieb in der Ausgangssprache. Direkt aufeinanderfolgende Objekte derselben Zeile mit gleicher Schrift, Größe und Farbe werden jetzt zuerst zu Zeilen zusammengefasst und dann übersetzt (bei der Testseite 265 statt 5.163 Anfragen).
- Wörter mit Ligaturen (ff, fi, fl) werden nicht mehr verstümmelt.
- Seiten mit Tausenden Textobjekten werden deutlich schneller geschrieben (Testseite: 3,6 s statt über 3 Minuten).

## 0.1.20 — 2026-12-11

- „Im Editor öffnen“ während einer laufenden Quick-Assist-Übersetzung: Der Editor blieb manchmal leer, weil seine Anfrage mit „Eine Textverarbeitung läuft bereits.“ abgelehnt wurde. Die zweite Anfrage wartet jetzt, bis die erste fertig ist, und wird dann ausgeführt.

## 0.1.19 — 2026-12-11

- Vorlesen: Die Grenze von 5.000 Zeichen kam von der App, nicht von Edge. Texte bis 30.000 Zeichen werden jetzt an Zeilen- oder Satzenden in Abschnitte zu höchstens 3.000 Zeichen geteilt und nahtlos nacheinander vorgelesen. Edge begrenzt nur die Größe einer einzelnen Nachricht (64 KB).
- Die Zeitgrenze gilt pro Abschnitt, die Audiogrenze liegt bei 32 MB (etwa 90 Minuten).

## 0.1.18 — 2026-12-11

- Web · experimentell (Test): Der kostenlose DeepL-Webübersetzer erlaubt ohne Anmeldung nur 1.500 Zeichen pro Anfrage. Längere Texte (bis 15.000 Zeichen) werden jetzt an Zeilen- oder Satzenden in Abschnitte zu höchstens 1.500 Zeichen geteilt, mit 2 Sekunden Pause nacheinander gesendet und wieder zusammengesetzt. Lehnt der Server einen Abschnitt ab, bricht die ganze Übersetzung ab.
- Bereits übersetzte Abschnitte werden zwischengespeichert. Wird ein langer Text bearbeitet, gehen nur die geänderten Abschnitte erneut an den Server.

## 0.1.17 — 2026-12-11

- „DeepL API Free“ und „DeepL API Pro“ sind zu einer Option „DeepL API“ zusammengelegt, passend zu den heutigen DeepL-Tarifen (Developer, Growth, Enterprise sowie die alten Free/Pro-Tarife).
- Die App erkennt am API-Key, welcher Server zuständig ist: Keys mit `:fx` gehen an api-free.deepl.com, alle anderen an api.deepl.com. Lehnt der Server den Key ab (403), wird einmal der andere Server versucht.
- Bestehende Einstellungen (`api_free`, `api_pro`) werden automatisch übernommen.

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
