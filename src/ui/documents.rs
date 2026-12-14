//! Local file translation. No account page, remote webview or document upload.
use super::{AppState, lock};
use crate::{
    core::{TranslationRequest, WritingStyle, config::ProviderMode},
    provider::{TranslationProvider, api::ApiProvider},
};
use base64::Engine;
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tauri::{Emitter, Manager, State};

type ActiveJob = Arc<Mutex<Option<(String, Arc<AtomicBool>)>>>;

#[derive(Default)]
pub struct Jobs {
    active: ActiveJob,
    output: Mutex<Option<(String, String, Vec<u8>)>>,
    // Where the finished document was saved, to open it from the app.
    saved: Mutex<Option<(String, PathBuf)>>,
    // A copy of the original to open; removed with the next one or at exit.
    original: Mutex<Option<tempfile::TempDir>>,
}
// The worker owns the reservation, even if the invoking future is dropped.
struct Reservation {
    active: ActiveJob,
    cancel: Arc<AtomicBool>,
}
impl Drop for Reservation {
    fn drop(&mut self) {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if active
            .as_ref()
            .is_some_and(|(_, flag)| Arc::ptr_eq(flag, &self.cancel))
        {
            *active = None;
        }
    }
}
impl Jobs {
    fn reserve(&self, id: String) -> Result<Reservation, String> {
        let mut active = lock(&self.active)?;
        if active.is_some() {
            return Err("A document translation is already running.".into());
        }
        let cancel = Arc::new(AtomicBool::new(false));
        *active = Some((id, cancel.clone()));
        Ok(Reservation {
            active: self.active.clone(),
            cancel,
        })
    }
}

#[derive(Clone, Serialize)]
pub struct Progress {
    id: String,
    completed: usize,
    // 0 while the number of texts is not known.
    total: usize,
    characters: usize,
}
#[derive(Serialize)]
pub struct Completed {
    id: String,
    name: String,
    bytes: usize,
    segments: usize,
}

/// Pass 1 collects the texts without changing the document, so they can be sent in
/// batches; pass 2 writes the document from the cache. Returns the output and the
/// number of translated text sections.
#[allow(clippy::too_many_arguments)]
fn translate_in_batches(
    bytes: Vec<u8>,
    extension: &str,
    provider: &dyn TranslationProvider,
    template: &TranslationRequest,
    runtime: &tokio::runtime::Handle,
    cancel: &AtomicBool,
    deadline: Option<tokio::time::Instant>,
    progress: impl Fn(usize, usize, usize),
) -> anyhow::Result<(Vec<u8>, usize)> {
    let mut cache = HashMap::new();
    let mut cache_bytes = 0usize;
    let mut completed = 0;
    let mut characters = 0;
    let mut stop = || {
        anyhow::ensure!(
            !cancel.load(Ordering::Acquire),
            "Document translation cancelled."
        );
        Ok(())
    };
    // Pass 1 collects the texts without changing the document, so they can be sent
    // in batches (up to 50 per API request) instead of one request per text.
    let mut pending = Vec::new();
    let mut seen = HashSet::new();
    crate::document::translate_cancellable(
        bytes.clone(),
        extension,
        |text| {
            // A repeated text is sent once, so it counts once.
            if seen.insert(text.to_owned()) {
                characters += text.chars().count();
                completed += 1;
                anyhow::ensure!(
                    characters <= 300_000 && completed <= 10_000,
                    "Document exceeds 300,000 characters or 10,000 text sections."
                );
                pending.push(text.to_owned());
            }
            Ok(text.to_owned())
        },
        &mut stop,
    )?;
    let (mut start, mut sent_characters) = (0, 0);
    while start < pending.len() {
        let (mut end, mut size) = (start, 0);
        // DeepL caps a request at 50 texts and 128 KiB.
        while end < pending.len()
            && end - start < 50
            && (end == start || size + pending[end].len() <= 100_000)
        {
            size += pending[end].len();
            end += 1;
        }
        let batch = &pending[start..end];
        let results = runtime.block_on(provider_with_limits(
            async {
                provider
                    .translate_many(template, batch)
                    .await
                    .map_err(anyhow::Error::from)
            },
            cancel,
            deadline,
        ))?;
        for (text, result) in batch.iter().zip(results) {
            remember(&mut cache, &mut cache_bytes, text, or_source(text, result))?;
            sent_characters += text.chars().count();
        }
        start = end;
        progress(start, pending.len(), sent_characters);
    }
    // Pass 2 writes the document from the cache; misses still go out one by one.
    let (mut sections, mut completed) = (completed, 0);
    let output = crate::document::translate_cancellable(
        bytes,
        extension,
        |text| {
            anyhow::ensure!(
                !cancel.load(Ordering::Acquire),
                "Document translation cancelled."
            );
            let translated = if let Some(value) = cache.get(text) {
                String::clone(value)
            } else {
                characters += text.chars().count();
                sections += 1;
                anyhow::ensure!(
                    characters <= 300_000 && sections <= 10_000,
                    "Document exceeds 300,000 characters or 10,000 text sections."
                );
                let request = TranslationRequest {
                    text: text.into(),
                    ..template.clone()
                };
                let result = runtime.block_on(provider_with_limits(
                    async {
                        provider
                            .translate(&request)
                            .await
                            .map(|r| r.text)
                            .map_err(anyhow::Error::from)
                    },
                    cancel,
                    deadline,
                ))?;
                let result = or_source(text, result);
                remember(&mut cache, &mut cache_bytes, text, result.clone())?;
                progress(completed + 1, 0, characters);
                result
            };
            completed += 1;
            Ok(translated)
        },
        &mut stop,
    )?;
    Ok((output, completed))
}

/// An empty translation (a lone footnote, a name DeepL drops) keeps the source text
/// instead of failing the whole document.
fn or_source(text: &str, result: String) -> String {
    if result.trim().is_empty() {
        text.to_owned()
    } else {
        result
    }
}

fn remember(
    cache: &mut HashMap<String, String>,
    cache_bytes: &mut usize,
    text: &str,
    result: String,
) -> anyhow::Result<()> {
    anyhow::ensure!(result.len() <= 20_000, "Translation is too large.");
    *cache_bytes = cache_bytes
        .checked_add(text.len() + result.len())
        .ok_or_else(|| anyhow::anyhow!("Translation memory is too large."))?;
    anyhow::ensure!(
        *cache_bytes <= 16 * 1024 * 1024,
        "Translation memory exceeds 16 MB."
    );
    cache.insert(text.to_owned(), result);
    Ok(())
}

async fn provider_with_limits<T>(
    future: impl std::future::Future<Output = anyhow::Result<T>>,
    cancel: &AtomicBool,
    deadline: Option<tokio::time::Instant>,
) -> anyhow::Result<T> {
    tokio::select! { biased;
        _ = async { if let Some(deadline) = deadline { tokio::time::sleep_until(deadline).await } else { std::future::pending::<()>().await } } => Err(anyhow::anyhow!("PDF processing timed out.")),
        _ = async { while !cancel.load(Ordering::Acquire) { tokio::time::sleep(std::time::Duration::from_millis(50)).await } } => Err(anyhow::anyhow!("Document translation cancelled.")),
        result = future => result,
    }
}

#[tauri::command]
pub fn cancel_document(
    window: tauri::WebviewWindow,
    jobs: State<'_, Jobs>,
    id: String,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Invalid window.".into());
    }
    if let Some((active, cancel)) = &*lock(&jobs.active)?
        && *active == id
    {
        cancel.store(true, Ordering::Release);
    }
    Ok(())
}

#[tauri::command]
pub async fn translate_document(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    id: String,
    name: String,
    encoded: String,
    source: String,
    target: String,
) -> Result<Completed, String> {
    if window.label() != "main" || id.len() > 100 || id.is_empty() {
        return Err("Invalid document request.".into());
    }
    let request = TranslationRequest {
        text: "validate".into(),
        source: source.clone(),
        target: target.clone(),
        style: WritingStyle::Default,
    };
    request.validate()?;
    if encoded.len() > crate::document::MAX_BYTES.div_ceil(3) * 4 {
        return Err("Up to 32 MB per document.".into());
    }
    let name = PathBuf::from(&name)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Invalid file name.")?
        .to_owned();
    let extension = PathBuf::from(&name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !["pdf", "docx", "pptx"].contains(&extension.as_str()) {
        return Err("Choose a PDF, DOCX or PPTX file.".into());
    }
    let jobs = app.state::<Jobs>();
    let reservation = jobs.reserve(id.clone())?;
    let cancel = reservation.cancel.clone();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| "Invalid file data.")?;
    if cancel.load(Ordering::Acquire) {
        return Err("Document translation cancelled.".into());
    }
    *lock(&jobs.output)? = None;
    let runtime = tokio::runtime::Handle::current();
    let worker_app = app.clone();
    let worker_id = id.clone();
    let output_name = format!(
        "{}_{}.{}",
        PathBuf::from(&name)
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy(),
        target,
        extension
    );
    let worker_name = output_name.clone();
    tokio::task::spawn_blocking(move || -> anyhow::Result<Completed> {
        let _reservation = reservation;
        let deadline = (extension == "pdf")
            .then(|| tokio::time::Instant::now() + crate::document::pdf_worker::OVERALL);
        let state = worker_app.state::<AppState>();
        let config = lock(&state.config).map_err(anyhow::Error::msg)?.clone();
        let api;
        let provider: &dyn TranslationProvider = if config.provider == ProviderMode::Web {
            &state.web
        } else {
            api = ApiProvider::new(state.api_client.clone());
            &api
        };
        let template = TranslationRequest {
            text: String::new(),
            source: source.clone(),
            target: target.clone(),
            style: WritingStyle::Default,
        };
        let (output, completed) = translate_in_batches(
            bytes,
            &extension,
            provider,
            &template,
            &runtime,
            &cancel,
            deadline,
            |completed, total, characters| {
                let _ = worker_app.emit_to(
                    "main",
                    "document-progress",
                    Progress {
                        id: worker_id.clone(),
                        completed,
                        total,
                        characters,
                    },
                );
            },
        )?;
        anyhow::ensure!(
            !cancel.load(Ordering::Acquire),
            "Document translation cancelled."
        );
        anyhow::ensure!(
            output.len() <= 128 * 1024 * 1024,
            "Output document is too large."
        );
        let bytes = output.len();
        *lock(&worker_app.state::<Jobs>().output).map_err(anyhow::Error::msg)? =
            Some((worker_id.clone(), worker_name.clone(), output));
        Ok(Completed {
            id: worker_id,
            name: worker_name,
            bytes,
            segments: completed,
        })
    })
    .await
    .map_err(|_| "Document processing failed.".to_string())
    .and_then(|r| r.map_err(|e| format!("{e:#}")))
}

#[tauri::command]
pub async fn save_document(
    window: tauri::Window,
    app: tauri::AppHandle,
    id: String,
) -> Result<bool, String> {
    if window.label() != "main" {
        return Err("Invalid window.".into());
    }
    let (name, bytes) = {
        let jobs = app.state::<Jobs>();
        let output = lock(&jobs.output)?;
        let (stored, name, bytes) = output.as_ref().ok_or("No finished document.")?;
        if *stored != id {
            return Err("Document is no longer current.".into());
        }
        (name.clone(), bytes.clone())
    };
    #[cfg(target_os = "linux")]
    let destination = choose_download_portal(&name, &super::ui_language(&app)).await?;
    #[cfg(not(target_os = "linux"))]
    let destination = {
        // The owned native dialog must run on the application's UI thread.
        let (tx, rx) = tokio::sync::oneshot::channel();
        let language = super::ui_language(&app);
        app.run_on_main_thread(move || {
            let mut destination = PathBuf::from(name);
            let result = if choose_download(&mut destination, &window, &language) {
                Some(destination)
            } else {
                None
            };
            let _ = tx.send(result);
        })
        .map_err(|e| e.to_string())?;
        let Some(destination) = rx.await.map_err(|e| e.to_string())? else {
            return Ok(false);
        };
        Some(destination)
    };
    let Some(destination) = destination else {
        return Ok(false);
    };
    let saved = destination.clone();
    tokio::task::spawn_blocking(move || {
        crate::export_origin::save(&destination, &bytes).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    *lock(&app.state::<Jobs>().saved)? = Some((id, saved));
    Ok(true)
}

/// Only documents are handed to the system's default application, never programs.
fn is_document(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["pdf", "docx", "pptx"].contains(&e.to_ascii_lowercase().as_str()))
}

async fn open_with_default_app(path: PathBuf) -> Result<(), String> {
    if !is_document(&path) {
        return Err("Choose a PDF, DOCX or PPTX file.".into());
    }
    tokio::task::spawn_blocking(move || {
        crate::share::open_external(&path.to_string_lossy()).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Opens the translated document where the user saved it.
#[tauri::command]
pub async fn open_saved_document(
    window: tauri::Window,
    app: tauri::AppHandle,
    id: String,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Invalid window.".into());
    }
    let path = lock(&app.state::<Jobs>().saved)?
        .as_ref()
        .filter(|(stored, _)| *stored == id)
        .map(|(_, path)| path.clone())
        .ok_or("Document is no longer current.")?;
    open_with_default_app(path).await
}

/// Opens the chosen original. The webview has no path of it, so a copy in a private
/// temporary folder is opened.
#[tauri::command]
pub async fn open_original_document(
    window: tauri::Window,
    app: tauri::AppHandle,
    name: String,
    encoded: String,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Invalid window.".into());
    }
    if encoded.len() > crate::document::MAX_BYTES.div_ceil(3) * 4 {
        return Err("Up to 32 MB per document.".into());
    }
    let name = PathBuf::from(&name)
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("Invalid file name.")?
        .to_owned();
    if !is_document(std::path::Path::new(&name)) {
        return Err("Choose a PDF, DOCX or PPTX file.".into());
    }
    let (folder, path) =
        tokio::task::spawn_blocking(move || -> Result<(tempfile::TempDir, PathBuf), String> {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .map_err(|_| "Invalid file data.")?;
            let folder = tempfile::tempdir().map_err(|e| e.to_string())?;
            let path = folder.path().join(name);
            std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
            Ok((folder, path))
        })
        .await
        .map_err(|e| e.to_string())??;
    // Replacing the previous folder removes its copy.
    *lock(&app.state::<Jobs>().original)? = Some(folder);
    open_with_default_app(path).await
}

#[cfg(target_os = "windows")]
fn choose_download(
    destination: &mut std::path::PathBuf,
    owner: &tauri::Window,
    language: &str,
) -> bool {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let mut filename = vec![0u16; 32768];
    let name = destination
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    for (out, c) in filename.iter_mut().take(32767).zip(name.encode_utf16()) {
        *out = c;
    }
    let all_files = crate::core::native_text::native_text(
        language,
        crate::core::native_text::NativeText::AllFiles,
    );
    let filter: Vec<u16> = format!("{all_files}\0*.*\0\0").encode_utf16().collect();
    let mut dialog: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    dialog.hwndOwner = owner
        .hwnd()
        .map(|h| h.0 as _)
        .unwrap_or(std::ptr::null_mut());
    dialog.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    dialog.lpstrFile = filename.as_mut_ptr();
    dialog.nMaxFile = filename.len() as u32;
    dialog.lpstrFilter = filter.as_ptr();
    dialog.Flags = OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST;
    if unsafe { GetSaveFileNameW(&mut dialog) } == 0 {
        return false;
    }
    let end = filename
        .iter()
        .position(|c| *c == 0)
        .unwrap_or(filename.len());
    *destination = std::path::PathBuf::from(String::from_utf16_lossy(&filename[..end]));
    destination.is_absolute()
}
#[cfg(target_os = "linux")]
async fn choose_download_portal(name: &str, language: &str) -> Result<Option<PathBuf>, String> {
    use ashpd::desktop::{ResponseError, file_chooser::SelectedFiles};
    let response = async {
        SelectedFiles::save_file()
            .title(crate::core::native_text::native_text(
                language,
                crate::core::native_text::NativeText::SaveDocument,
            ))
            .current_name(name)
            .modal(true)
            .send()
            .await?
            .response()
    }
    .await;
    match response {
        Ok(files) => {
            let uri = files.uris().first().ok_or("No save location received.")?;
            let path = tauri::Url::parse(uri.as_str())
                .map_err(|_| "Invalid local save location.")?
                .to_file_path()
                .map_err(|_| "Invalid local save location.")?;
            if !path.is_absolute() {
                return Err("Invalid save location.".into());
            }
            Ok(Some(path))
        }
        Err(ashpd::Error::Response(ResponseError::Cancelled)) => Ok(None),
        Err(error) => Err(format!("Save dialog could not be opened: {error}")),
    }
}
#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn choose_download(
    _destination: &mut std::path::PathBuf,
    _owner: &tauri::Window,
    _language: &str,
) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Default)]
    struct Counting {
        batches: std::sync::Mutex<Vec<usize>>,
        singles: std::sync::atomic::AtomicUsize,
    }
    #[async_trait::async_trait]
    impl TranslationProvider for Counting {
        async fn translate(
            &self,
            request: &TranslationRequest,
        ) -> Result<crate::core::Translation, crate::provider::ProviderError> {
            self.singles.fetch_add(1, Ordering::SeqCst);
            Ok(crate::core::Translation {
                text: request.text.to_uppercase(),
                detected_source: "DE".into(),
                target: String::new(),
            })
        }
        async fn write(
            &self,
            request: &TranslationRequest,
        ) -> Result<crate::core::Translation, crate::provider::ProviderError> {
            self.translate(request).await
        }
        async fn translate_many(
            &self,
            _: &TranslationRequest,
            texts: &[String],
        ) -> Result<Vec<String>, crate::provider::ProviderError> {
            self.batches.lock().unwrap().push(texts.len());
            Ok(texts.iter().map(|text| text.to_uppercase()).collect())
        }
    }
    fn docx(paragraphs: &str) -> Vec<u8> {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, data) in [
            (
                "[Content_Types].xml",
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#.to_string(),
            ),
            (
                "word/document.xml",
                format!(r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{paragraphs}</w:body></w:document>"#),
            ),
        ] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(data.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }
    fn template() -> TranslationRequest {
        TranslationRequest {
            text: String::new(),
            source: "DE".into(),
            target: "EN-GB".into(),
            style: WritingStyle::Default,
        }
    }
    #[test]
    fn only_documents_are_opened_with_the_default_application() {
        for name in ["a.pdf", "Bericht.DOCX", "/tmp/x/folien.pptx"] {
            assert!(is_document(std::path::Path::new(name)), "{name}");
        }
        for name in ["a.exe", "a.pdf.bat", "pdf", "a.docm", ""] {
            assert!(!is_document(std::path::Path::new(name)), "{name}");
        }
    }
    #[test]
    fn repeated_texts_count_once_against_the_document_limits() {
        // 400,000 characters in all, but one text of 4,000 sent once.
        let paragraph = format!("<w:p><w:r><w:t>{}</w:t></w:r></w:p>", "wort ".repeat(800));
        let provider = Counting::default();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (_, completed) = translate_in_batches(
            docx(&paragraph.repeat(100)),
            "docx",
            &provider,
            &template(),
            runtime.handle(),
            &AtomicBool::new(false),
            None,
            |_, _, _| {},
        )
        .unwrap();
        assert_eq!(
            (completed, provider.batches.lock().unwrap().as_slice()),
            (100, &[1][..])
        );
        // Eighty different texts of that size are over the limit.
        let different: String = (0..80)
            .map(|i| paragraph.replacen("wort", &format!("wort{i}"), 1))
            .collect();
        assert!(
            translate_in_batches(
                docx(&different),
                "docx",
                &provider,
                &template(),
                runtime.handle(),
                &AtomicBool::new(false),
                None,
                |_, _, _| {},
            )
            .is_err()
        );
    }
    #[test]
    fn documents_are_translated_in_batches_of_fifty_without_single_requests() {
        use std::io::Read;
        let paragraphs: String = (1..=60)
            .map(|i| format!("<w:p><w:r><w:t>Absatz {}</w:t></w:r></w:p>", "x".repeat(i)))
            .collect();
        let input = docx(&paragraphs);
        let provider = Counting::default();
        let template = TranslationRequest {
            text: String::new(),
            source: "DE".into(),
            target: "EN-GB".into(),
            style: WritingStyle::Default,
        };
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let reports = std::sync::Mutex::new(Vec::new());
        let (output, completed) = translate_in_batches(
            input,
            "docx",
            &provider,
            &template,
            runtime.handle(),
            &AtomicBool::new(false),
            None,
            |done, total, _| reports.lock().unwrap().push((done, total)),
        )
        .unwrap();
        assert_eq!(*provider.batches.lock().unwrap(), [50, 10]);
        assert_eq!(provider.singles.load(Ordering::SeqCst), 0);
        assert_eq!(completed, 60);
        // Every report names the total, so the bar can show a share.
        assert_eq!(*reports.lock().unwrap(), [(50, 60), (60, 60)]);
        let mut xml = String::new();
        zip::ZipArchive::new(std::io::Cursor::new(output))
            .unwrap()
            .by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(
            xml.contains("ABSATZ XXX<") && !xml.contains("Absatz"),
            "{xml}"
        );
    }
    #[test]
    fn empty_translations_keep_the_source_text() {
        assert_eq!(or_source("[1]", " ".into()), "[1]");
        assert_eq!(or_source("Mai", "Maj".into()), "Maj");
    }
    #[test]
    fn reservation_blocks_decode_overlap_and_releases_on_decode_failure() {
        let jobs = Jobs::default();
        let decode = || -> Result<(), String> {
            let _reservation = jobs.reserve("first".into())?;
            assert!(jobs.reserve("second".into()).is_err());
            base64::engine::general_purpose::STANDARD
                .decode("invalid!")
                .map_err(|_| "decode failed".to_string())?;
            Ok(())
        };
        assert!(decode().is_err());
        assert!(jobs.reserve("third".into()).is_ok());
    }
    #[test]
    fn worker_reservation_survives_cancellation_until_worker_drops() {
        let jobs = Jobs::default();
        let reservation = jobs.reserve("first".into()).unwrap();
        reservation.cancel.store(true, Ordering::Release);
        assert!(jobs.reserve("second".into()).is_err());
        let worker = std::thread::spawn(move || {
            drop(reservation);
        });
        worker.join().unwrap();
        assert!(jobs.reserve("third".into()).is_ok());
    }
}

#[cfg(test)]
mod deadline_tests {
    use super::*;
    #[tokio::test]
    async fn overall_deadline_interrupts_an_inflight_provider_request() {
        let cancel = AtomicBool::new(false);
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(10);
        let result = tokio::time::timeout(
            std::time::Duration::from_millis(200),
            provider_with_limits(
                std::future::pending::<anyhow::Result<()>>(),
                &cancel,
                Some(deadline),
            ),
        )
        .await;
        assert!(
            result.is_ok(),
            "overall deadline was ignored by provider broker"
        );
        assert!(
            result
                .unwrap()
                .unwrap_err()
                .to_string()
                .contains("timed out")
        );
    }
}
