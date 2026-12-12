//! Local file translation. No account page, remote webview or document upload.
use super::{AppState, lock};
use crate::{
    core::{TranslationRequest, WritingStyle, config::ProviderMode},
    provider::{TranslationProvider, api::ApiProvider},
};
use base64::Engine;
use serde::Serialize;
use std::{
    collections::HashMap,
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
    characters: usize,
}
#[derive(Serialize)]
pub struct Completed {
    id: String,
    name: String,
    bytes: usize,
    segments: usize,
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
        let mut cache = HashMap::new();
        let mut cache_bytes = 0usize;
        let mut completed = 0;
        let mut characters = 0;
        let output = crate::document::translate_cancellable(
            bytes,
            &extension,
            |text| {
                anyhow::ensure!(
                    !cancel.load(Ordering::Acquire),
                    "Document translation cancelled."
                );
                characters += text.chars().count();
                anyhow::ensure!(
                    characters <= 300_000 && completed < 10_000,
                    "Document exceeds 300,000 characters or 10,000 text sections."
                );
                let translated = if let Some(value) = cache.get(text) {
                    String::clone(value)
                } else {
                    let request = TranslationRequest {
                        text: text.into(),
                        source: source.clone(),
                        target: target.clone(),
                        style: WritingStyle::Default,
                    };
                    let result = runtime.block_on(provider_with_limits(
                        async {
                            provider
                                .translate(&request)
                                .await
                                .map(|r| r.text)
                                .map_err(anyhow::Error::from)
                        },
                        &cancel,
                        deadline,
                    ))?;
                    anyhow::ensure!(result.len() <= 20_000, "Translation is too large.");
                    cache_bytes = cache_bytes
                        .checked_add(text.len() + result.len())
                        .ok_or_else(|| anyhow::anyhow!("Translation memory is too large."))?;
                    anyhow::ensure!(
                        cache_bytes <= 16 * 1024 * 1024,
                        "Translation memory exceeds 16 MB."
                    );
                    cache.insert(text.to_owned(), result.clone());
                    result
                };
                completed += 1;
                let _ = worker_app.emit_to(
                    "main",
                    "document-progress",
                    Progress {
                        id: worker_id.clone(),
                        completed,
                        characters,
                    },
                );
                Ok(translated)
            },
            &mut || {
                anyhow::ensure!(
                    !cancel.load(Ordering::Acquire),
                    "Document translation cancelled."
                );
                Ok(())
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
    tokio::task::spawn_blocking(move || {
        crate::export_origin::save(&destination, &bytes).map_err(|e| e.to_string())?;
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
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
