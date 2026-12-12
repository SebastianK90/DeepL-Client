//! Texts shown outside the web UI (native dialogs, window titles, portal
//! descriptions), so the frontend catalog cannot translate them.

// Some variants are used on Windows only (file filter), others on Linux only (portals).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NativeText {
    StartupFailed,
    SaveDocument,
    AllFiles,
    TranslateSelection,
    SelectArea,
}

/// Columns: German, English, Czech, French, Japanese, Italian; English is the fallback.
pub fn native_text(language: &str, text: NativeText) -> &'static str {
    let row = match text {
        NativeText::StartupFailed => [
            "DeepL Client konnte nicht gestartet werden",
            "DeepL Client could not be started",
            "DeepL Client se nepodařilo spustit",
            "DeepL Client n’a pas pu démarrer",
            "DeepL Client を起動できませんでした",
            "Impossibile avviare DeepL Client",
        ],
        NativeText::SaveDocument => [
            "Dokument speichern",
            "Save document",
            "Uložit dokument",
            "Enregistrer le document",
            "ドキュメントを保存",
            "Salva documento",
        ],
        NativeText::AllFiles => [
            "Alle Dateien",
            "All files",
            "Všechny soubory",
            "Tous les fichiers",
            "すべてのファイル",
            "Tutti i file",
        ],
        NativeText::TranslateSelection => [
            "Markierten Text übersetzen",
            "Translate selected text",
            "Přeložit vybraný text",
            "Traduire le texte sélectionné",
            "選択したテキストを翻訳",
            "Traduci il testo selezionato",
        ],
        NativeText::SelectArea => [
            "DeepL – Bereich auswählen",
            "DeepL – Select area",
            "DeepL – Vybrat oblast",
            "DeepL – Sélectionner une zone",
            "DeepL – 範囲を選択",
            "DeepL – Seleziona area",
        ],
    };
    let column = match language {
        "de" => 0,
        "cs" => 2,
        "fr" => 3,
        "ja" => 4,
        "it" => 5,
        _ => 1,
    };
    row[column]
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_ui_language_has_its_own_text_and_unknown_languages_use_english() {
        let text = NativeText::SaveDocument;
        assert_eq!(native_text("de", text), "Dokument speichern");
        assert_eq!(native_text("xx", text), "Save document");
        let all: std::collections::HashSet<_> = ["de", "en", "cs", "fr", "ja", "it"]
            .iter()
            .map(|language| native_text(language, NativeText::AllFiles))
            .collect();
        assert_eq!(all.len(), 6);
    }
}
