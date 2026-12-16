# DeepL Client

Independent desktop translation client for **Windows x64** and **Linux x64**, built with Rust and Tauri 2. The interface supports English, German, Czech, French, Japanese and Italian. This project is not affiliated with or endorsed by DeepL or Microsoft.

## Features

- Translation through the DeepL API (any plan; the key selects the free or paid server), an experimental DeepL web provider, Google Cloud Translation (Basic) or Google Gemini.
- Write mode through DeepL or Gemini, contextual alternatives and dictionary lookup.
- Resizable Quick Assist with a searchable language menu, copy and edit actions.
- Local image OCR, screenshot area selection and file drag and drop.
- PDF, DOCX and PPTX translation with local document parsing.
- Microsoft Edge text-to-speech, history, favorites, tray controls and light/dark themes.

**Privacy:** OCR and document parsing run locally. Translation sends extracted text to the selected provider; speech sends text to Microsoft. Alternatives/dictionary features use DeepL's interactive web service even when API translation is selected. See [data handling](docs/PRIVACY.md).

## Getting started

Download the Windows EXE or Linux AppImage from [Releases](https://github.com/SebastianK90/DeepL-Client/releases), or build from source using the [Windows and Linux instructions](docs/BUILD.md). Windows builds use MSVC and embed the WebView2 loader and C runtime; the **Microsoft Edge WebView2 Runtime** must still be installed on the system.

**The app starts in the tray by default.** Open the main window from the tray menu. Disable **Start in tray** in Settings to show the main window on future launches. The preference takes effect on the next application start.

Choose a provider in Settings. Official API translation requires your own DeepL API key, stored in the operating system's credential store. The experimental web provider requires no API key but uses an undocumented service interface and may stop working. Write availability depends on the selected service and account permissions.

Text translation, Write and documents each have their own service setting:

| Service | Text | Write | Documents | Key |
| --- | --- | --- | --- | --- |
| DeepL API | yes | yes (plan permitting) | yes | DeepL API key |
| DeepL web (experimental) | yes | yes | yes | none |
| Google Cloud Translation (Basic, v2) | yes | no | yes | Google Cloud API key with the Cloud Translation API enabled |
| Google Gemini | yes, up to 15,000 characters | yes | no | Google AI Studio API key |

Google prices Cloud Translation by character; at the time of writing the first 500,000 characters per month are free (see [Cloud Translation pricing](https://cloud.google.com/translate/pricing)). Gemini translates and rewrites by instruction: the model name is a setting (default `gemini-3.5-flash-lite`), free-tier limits are low, and an AI model can occasionally change meaning. Google's terms for unpaid Gemini use differ by region; check them before using it for others. Each key is stored separately in the operating system's credential store.

To see what a service answered, start the app from a terminal with `DEEPL_CLIENT_DEBUG=1`: each response's status and first 4,000 characters are printed there. Responses contain the translated text but never the key.

Quick Assist shortcuts:

| Desktop | Shortcut and behavior |
| --- | --- |
| Windows / Linux X11 | Select text, hold Ctrl and press C twice. Uses clipboard text. |
| KDE Plasma / Wayland | Select text and press the shortcut approved by the desktop portal, suggested **Ctrl+Alt+D**. Reads the PRIMARY selection; missing selection produces a message. |

Wayland behavior depends on the compositor, portal and source application's selection support. On Windows and KDE Plasma, left-clicking the tray icon opens the main window; double-clicking also works. Right-click for the tray menu. Closing the main window hides it in the tray; use the tray's Quit action to exit.

Resize Quick Assist using any edge or corner, including the grip at the bottom right. Its title bar shows the selected placement policy: pointer, centered, or remembered position. The language menu opens above or below according to available screen space, keeping its search field next to Quick Assist.

On KDE Wayland with XWayland available, the app uses the X11 window backend so Quick Assist can remember its position and open near the pointer. The desktop session, selection shortcut and screenshot integration still use Wayland. An explicitly set `GDK_BACKEND` is respected; native Wayland does not support these global window-placement features.

Pointer placement on KDE Wayland reads the compositor's current cursor through a temporary KWin script and converts the selected output's coordinates to the app's window coordinates. The query runs once per invocation and is removed afterward; no KWin settings are installed. If the query is unavailable, Quick Assist opens centered and reports the fallback.

## Document limitations

PDF translation preserves independently positioned cells and keeps numeric values in their original columns. It does not implement complete table reflow. Long translations are fitted within the original space or rejected if they cannot fit readably. Scanned-image PDFs and nested Form XObjects are not supported by the PDF translation path; signed PDFs are rejected. Image OCR is available separately. Office layout also depends on the fonts and application used to open the result.

## Development

See [build and verification](docs/BUILD.md), [architecture](docs/ARCHITECTURE.md), [contributing](CONTRIBUTING.md) and [security reporting](SECURITY.md). CI builds Windows and Linux artifacts without publishing a release. Native Windows GUI checks are separate from Wine-based runtime checks.

Local build caches, user data, private documents, screenshots, historical audit evidence and proprietary application analysis excerpts are excluded from the source distribution.

## License

Original project code is licensed under the [MIT License](LICENSE). Third-party code, fonts and runtime components retain their own licenses; see [third-party notices](docs/THIRD_PARTY.md). DeepL and Microsoft services remain subject to their own terms.
