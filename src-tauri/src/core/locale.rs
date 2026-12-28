//! Shared persisted language codes and OS locale normalization.
pub const LANGUAGES: [&str; 19] = [
    "en", "zh-Hans", "zh-Hant", "ja", "de", "ko", "fr", "ru", "es", "pt-BR", "it", "th", "vi", "id",
    "tr", "pl", "nl", "uk", "ar",
];
pub fn is_language(value: &str) -> bool {
    LANGUAGES.contains(&value)
}
pub fn language_for_locale(value: &str) -> &'static str {
    let value = value.to_lowercase().replace('_', "-");
    let parts: Vec<_> = value.split('-').collect();
    match parts[0] {
        "zh" => {
            if parts.contains(&"hant") {
                return "zh-Hant";
            }
            if parts.contains(&"hans") {
                return "zh-Hans";
            }
            if parts
                .iter()
                .skip(1)
                .any(|part| matches!(*part, "tw" | "hk" | "mo"))
            {
                "zh-Hant"
            } else {
                "zh-Hans"
            }
        }
        "ja" => "ja",
        "de" => "de",
        "ko" => "ko",
        "fr" => "fr",
        "ru" => "ru",
        "es" => "es",
        "pt" => "pt-BR",
        "it" => "it",
        "th" => "th",
        "vi" => "vi",
        "id" | "in" => "id",
        "tr" => "tr",
        "pl" => "pl",
        "nl" => "nl",
        "uk" => "uk",
        "ar" => "ar",
        _ => "en",
    }
}
/// Native dialogs use the same saved choice as the renderer, with OS fallback.
pub fn preferred_language(saved: &str, system_locale: &str) -> &'static str {
    LANGUAGES
        .iter()
        .copied()
        .find(|language| *language == saved)
        .unwrap_or_else(|| language_for_locale(system_locale))
}

pub fn png_filter_label(language: &str) -> &'static str {
    match language {
        "zh-Hans" => "PNG 图片",
        "zh-Hant" => "PNG 圖片",
        "ja" => "PNG 画像",
        "de" => "PNG-Bild",
        "ko" => "PNG 이미지",
        "fr" => "Image PNG",
        "ru" => "Изображение PNG",
        "es" => "Imagen PNG",
        "pt-BR" => "Imagem PNG",
        "it" => "Immagine PNG",
        "th" => "ภาพ PNG",
        "vi" => "Ảnh PNG",
        "id" => "Gambar PNG",
        "tr" => "PNG görüntüsü",
        "pl" => "Obraz PNG",
        "nl" => "PNG-afbeelding",
        "uk" => "Зображення PNG",
        "ar" => "صورة PNG",
        _ => "PNG image",
    }
}

/// Keep the small native Portal labels here rather than embedding full UI
/// dictionaries just to read three strings. The frontend parity test checks
/// these labels against the complete application dictionaries.
#[cfg(any(target_os = "linux", test))]
pub fn shortcut_descriptions(language: &str) -> [&'static str; 3] {
    match language {
        "zh-Hans" => ["截图 / 录屏", "暂停/继续录制", "停止录制"],
        "zh-Hant" => ["截圖 / 錄影", "暫停/繼續錄製", "停止錄製"],
        "ja" => ["キャプチャ", "録画を一時停止／再開", "録画を停止"],
        "de" => [
            "Aufnehmen",
            "Aufnahme pausieren / fortsetzen",
            "Aufnahme beenden",
        ],
        "ko" => ["캡처", "녹화 일시 정지/재개", "녹화 중지"],
        "fr" => [
            "Capturer",
            "Suspendre/Reprendre l’enregistrement",
            "Arrêter l’enregistrement",
        ],
        "ru" => ["Захват", "Пауза/Продолжить запись", "Остановить запись"],
        "es" => ["Capturar", "Pausar/reanudar grabación", "Detener grabación"],
        "pt-BR" => ["Capturar", "Pausar/retomar gravação", "Parar gravação"],
        "it" => ["Acquisisci", "Pausa/Riprendi registrazione", "Interrompi registrazione"],
        "th" => ["จับภาพ", "หยุดชั่วคราว/บันทึกต่อ", "หยุดบันทึก"],
        "vi" => ["Chụp màn hình", "Tạm dừng/Tiếp tục ghi hình", "Dừng ghi hình"],
        "id" => ["Tangkap", "Jeda/Lanjutkan Rekaman", "Hentikan Rekaman"],
        "tr" => ["Yakala", "Kaydı Duraklat/Sürdür", "Kaydı Durdur"],
        "pl" => ["Przechwyć", "Wstrzymaj/Wznów nagrywanie", "Zatrzymaj nagrywanie"],
        "nl" => ["Vastleggen", "Opname pauzeren/hervatten", "Opname stoppen"],
        "uk" => ["Захопити", "Призупинити/Відновити запис", "Зупинити запис"],
        "ar" => ["التقاط", "إيقاف التسجيل مؤقتًا أو استئنافه", "إيقاف التسجيل"],
        _ => ["Capture", "Pause/Resume Recording", "Stop Recording"],
    }
}

#[cfg(test)]
mod tests {
    use super::{is_language, language_for_locale, png_filter_label, preferred_language, shortcut_descriptions, LANGUAGES};

    #[test]
    fn supported_languages_are_unique_canonical_persisted_codes() {
        assert_eq!(LANGUAGES, [
            "en", "zh-Hans", "zh-Hant", "ja", "de", "ko", "fr", "ru",
            "es", "pt-BR", "it", "th", "vi", "id", "tr", "pl", "nl", "uk", "ar",
        ]);
        for (index, language) in LANGUAGES.iter().enumerate() {
            assert!(is_language(language));
            assert!(!LANGUAGES[..index].contains(language));
            assert_eq!(language_for_locale(language), *language);
        }
        for input in ["", "unknown", "en-US", "zh-CN", "zh-hant", "de-DE", "pt", "pt-PT", "pt-br", "pt_BR", "in", "in-ID", "es-ES", "EN", " id "] {
            assert!(!is_language(input), "{input}");
        }
    }

    #[test]
    fn resolves_regional_case_and_underscore_locale_aliases() {
        for (input, expected) in [
            ("en_GB", "en"), ("ja-JP", "ja"), ("de-AT", "de"),
            ("ko_KR", "ko"), ("fr-CA", "fr"), ("ru-RU", "ru"),
            ("es-ES", "es"), ("ES_mx", "es"), ("es-419", "es"),
            ("pt", "pt-BR"), ("pt-BR", "pt-BR"), ("PT_br", "pt-BR"),
            ("pt-PT", "pt-BR"), ("pt_AO", "pt-BR"), ("pt-MZ", "pt-BR"),
            ("it-CH", "it"), ("TH_th", "th"), ("vi_VN", "vi"),
            ("id-ID", "id"), ("ID_id", "id"), ("in", "id"), ("IN_id", "id"),
            ("tr-TR", "tr"), ("PL_pl", "pl"), ("nl-BE", "nl"), ("uk_UA", "uk"),
            ("ar-SA", "ar"), ("AR_EG", "ar"), ("ar-Arab-MA", "ar"),
        ] {
            assert_eq!(language_for_locale(input), expected, "{input}");
        }
    }

    #[test]
    fn chinese_scripts_override_regions_and_regions_select_defaults() {
        for (input, expected) in [
            ("zh", "zh-Hans"), ("zh-CN", "zh-Hans"), ("zh_SG", "zh-Hans"),
            ("zh_TW", "zh-Hant"), ("ZH_hk", "zh-Hant"), ("zh-MO", "zh-Hant"),
            ("zh-Hant", "zh-Hant"), ("zh-Hant-HK", "zh-Hant"),
            ("zh-Hant-CN", "zh-Hant"), ("zh_Hant_SG", "zh-Hant"),
            ("zh-Hans-TW", "zh-Hans"), ("zh-Hans-HK", "zh-Hans"),
            ("ZH_hans_MO", "zh-Hans"),
        ] {
            assert_eq!(language_for_locale(input), expected, "{input}");
        }
    }

    #[test]
    fn unsupported_locales_do_not_match_language_prefixes() {
        for input in ["", "unknown", "arx-SA", "sv-SE", "zhx-TW", "ptx-BR", "ind-ID", "espanol", "english", "-pt", "ukrainian"] {
            assert_eq!(language_for_locale(input), "en", "{input}");
        }
    }

    #[test]
    fn every_saved_language_overrides_every_supported_system_language() {
        for saved in LANGUAGES {
            for system in LANGUAGES.into_iter().chain(["zh-TW", "pt-PT", "in-ID", "unknown", ""]) {
                assert_eq!(preferred_language(saved, system), saved, "{saved} / {system}");
            }
        }
    }

    #[test]
    fn absent_or_invalid_saved_choices_use_system_locale_not_saved_aliases() {
        for saved in ["", "invalid", "EN", "zh-TW", "pt-PT", "pt-br", "in", "es-ES"] {
            for system in LANGUAGES.into_iter().chain(["zh-TW", "zh-Hans-HK", "pt-PT", "IN_id", "unknown", ""]) {
                assert_eq!(preferred_language(saved, system), language_for_locale(system), "{saved} / {system}");
            }
        }
    }

    #[test]
    fn native_labels_cover_every_supported_language_without_english_fallback() {
        let png_labels = [
            "PNG image", "PNG 图片", "PNG 圖片", "PNG 画像", "PNG-Bild", "PNG 이미지",
            "Image PNG", "Изображение PNG", "Imagen PNG", "Imagem PNG", "Immagine PNG",
            "ภาพ PNG", "Ảnh PNG", "Gambar PNG", "PNG görüntüsü", "Obraz PNG",
            "PNG-afbeelding", "Зображення PNG", "صورة PNG",
        ];
        assert_eq!(png_labels.len(), LANGUAGES.len());
        let english = shortcut_descriptions("en");
        assert_eq!(english, ["Capture", "Pause/Resume Recording", "Stop Recording"]);
        for (language, png_label) in LANGUAGES.into_iter().zip(png_labels) {
            assert_eq!(png_filter_label(language), png_label, "{language}");
            for (label, fallback) in shortcut_descriptions(language).into_iter().zip(english) {
                assert!(!label.trim().is_empty(), "{language}");
                if language != "en" {
                    assert_ne!(label, fallback, "{language}");
                }
            }
        }
        assert_eq!(shortcut_descriptions("fr"), ["Capturer", "Suspendre/Reprendre l’enregistrement", "Arrêter l’enregistrement"]);
        assert_eq!(shortcut_descriptions("ru"), ["Захват", "Пауза/Продолжить запись", "Остановить запись"]);
        for language in ["", "unknown"] {
            assert_eq!(png_filter_label(language), "PNG image");
            assert_eq!(shortcut_descriptions(language), english);
        }
    }
}
