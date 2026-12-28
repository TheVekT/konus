use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Uk,
    Ru,
    De,
    Fr,
    Es,
    Pl,
    It,
    Pt,
    Tr,
    Zh,
    Ja,
    Ko,
}

impl Lang {
    /// Returns true if this language requires a CJK system fallback font on Windows.
    pub fn is_cjk(self) -> bool {
        matches!(self, Lang::Zh | Lang::Ja | Lang::Ko)
    }

    /// Parses a BCP-47 / POSIX locale string (e.g. `"uk-UA"`, `"ru_RU.UTF-8"`, `"zh-Hans-CN"`).
    pub fn from_locale_str(locale: &str) -> Option<Self> {
        let trimmed = locale.trim();
        if trimmed.is_empty()
            || trimmed.eq_ignore_ascii_case("C")
            || trimmed.eq_ignore_ascii_case("POSIX")
        {
            return None;
        }
        let primary = trimmed
            .split(|c: char| ['-', '_', '.', '@', ':'].contains(&c))
            .next()?
            .to_ascii_lowercase();
        match primary.as_str() {
            "en" => Some(Lang::En),
            "uk" => Some(Lang::Uk),
            "ru" => Some(Lang::Ru),
            "de" => Some(Lang::De),
            "fr" => Some(Lang::Fr),
            "es" => Some(Lang::Es),
            "pl" => Some(Lang::Pl),
            "it" => Some(Lang::It),
            "pt" => Some(Lang::Pt),
            "tr" => Some(Lang::Tr),
            "zh" => Some(Lang::Zh),
            "ja" => Some(Lang::Ja),
            "ko" => Some(Lang::Ko),
            _ => None,
        }
    }

    /// Maps a Windows primary LANGID (`langid & 0x3FF`) to a supported `Lang`.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn from_win32_langid(langid: u16) -> Option<Self> {
        match langid & 0x03FF {
            0x09 => Some(Lang::En),
            0x22 => Some(Lang::Uk),
            0x19 => Some(Lang::Ru),
            0x07 => Some(Lang::De),
            0x0C => Some(Lang::Fr),
            0x0A => Some(Lang::Es),
            0x15 => Some(Lang::Pl),
            0x10 => Some(Lang::It),
            0x16 => Some(Lang::Pt),
            0x1F => Some(Lang::Tr),
            0x04 => Some(Lang::Zh),
            0x11 => Some(Lang::Ja),
            0x12 => Some(Lang::Ko),
            _ => None,
        }
    }
}

pub struct Strings {
    // Empty / Drop states
    pub drop_prompt_title: &'static str,
    pub drop_prompt_sub: &'static str,
    pub drop_overlay_label: &'static str,
    pub init_error_title: &'static str,

    // Window & playback button tooltips
    pub tip_minimize: &'static str,
    pub tip_maximize: &'static str,
    pub tip_restore: &'static str,
    pub tip_close: &'static str,
    pub tip_mute: &'static str,
    pub tip_unmute: &'static str,
    pub tip_back_10: &'static str,
    pub tip_fwd_10: &'static str,
    pub tip_play: &'static str,
    pub tip_pause: &'static str,
    pub tip_trim: &'static str,
    pub tip_delete: &'static str,
    pub tip_fs_enter: &'static str,
    pub tip_fs_exit: &'static str,
    pub tip_prev_video: &'static str,
    pub tip_next_video: &'static str,

    // Trim & Delete confirmation UI
    pub btn_save_as: &'static str,
    pub btn_cancel: &'static str,
    pub btn_delete: &'static str,
    pub confirm_delete_title: &'static str,
    pub filter_videos: &'static str,
    pub filter_all_files: &'static str,

    // Toasts & runtime messages
    pub toast_saved_prefix: &'static str,
    pub toast_trim_cancelled: &'static str,
    pub toast_deleted_prefix: &'static str,
    pub err_recycle_bin_unavailable: &'static str,
    pub err_delete_failed: &'static str,
    pub err_file_not_found: &'static str,
    pub err_open_failed: &'static str,
    pub err_cannot_overwrite_source: &'static str,
    pub err_invalid_trim_bounds: &'static str,
    pub err_trim_too_short: &'static str,
    pub err_ffmpeg_missing: &'static str,
    pub err_ffmpeg_spawn: &'static str,
    pub err_ffmpeg_wait: &'static str,
    pub err_ffmpeg_exit_code: &'static str,
    pub err_save_failed: &'static str,
    pub err_mpv_missing_win: &'static str,
    pub err_mpv_missing_unix: &'static str,
    pub err_mpv_create: &'static str,
    pub err_mpv_init: &'static str,
    pub err_mpv_gl: &'static str,
    pub err_mpv_protocol: &'static str,
    pub err_playback: &'static str,
}

static ACTIVE_LANG: OnceLock<Lang> = OnceLock::new();

pub fn current_lang() -> Lang {
    *ACTIVE_LANG.get_or_init(detect_system_lang)
}

pub fn tr() -> &'static Strings {
    strings_for(current_lang())
}

fn detect_system_lang() -> Lang {
    #[cfg(windows)]
    {
        if let Some(lang) = crate::win32::detect_windows_lang() {
            return lang;
        }
    }

    for var in ["LC_ALL", "LC_MESSAGES", "LANG", "LANGUAGE"] {
        if let Ok(val) = std::env::var(var) {
            for part in val.split(':') {
                if let Some(lang) = Lang::from_locale_str(part) {
                    return lang;
                }
            }
        }
    }

    Lang::En
}

pub fn strings_for(lang: Lang) -> &'static Strings {
    match lang {
        Lang::En => &STR_EN,
        Lang::Uk => &STR_UK,
        Lang::Ru => &STR_RU,
        Lang::De => &STR_DE,
        Lang::Fr => &STR_FR,
        Lang::Es => &STR_ES,
        Lang::Pl => &STR_PL,
        Lang::It => &STR_IT,
        Lang::Pt => &STR_PT,
        Lang::Tr => &STR_TR,
        Lang::Zh => &STR_ZH,
        Lang::Ja => &STR_JA,
        Lang::Ko => &STR_KO,
    }
}

static STR_EN: Strings = Strings {
    drop_prompt_title: "Drop a video file here",
    drop_prompt_sub: "or click to open",
    drop_overlay_label: "Drop to open",
    init_error_title: "Player initialization error",

    tip_minimize: "Minimize",
    tip_maximize: "Maximize",
    tip_restore: "Restore",
    tip_close: "Close",
    tip_mute: "Mute",
    tip_unmute: "Unmute",
    tip_back_10: "Skip back 10 s",
    tip_fwd_10: "Skip forward 10 s",
    tip_play: "Play",
    tip_pause: "Pause",
    tip_trim: "Trim",
    tip_delete: "Move to Recycle Bin",
    tip_fs_enter: "Full screen",
    tip_fs_exit: "Exit full screen",
    tip_prev_video: "Previous video",
    tip_next_video: "Next video",

    btn_save_as: "Save as",
    btn_cancel: "Cancel",
    btn_delete: "Delete",
    confirm_delete_title: "Move file to Recycle Bin?",
    filter_videos: "Videos",
    filter_all_files: "All files",

    toast_saved_prefix: "Saved",
    toast_trim_cancelled: "Saving cancelled",
    toast_deleted_prefix: "Moved to Recycle Bin",
    err_recycle_bin_unavailable: "Recycle Bin is not available for this drive",
    err_delete_failed: "Failed to move file to Recycle Bin",
    err_file_not_found: "File not found",
    err_open_failed: "Failed to open file",
    err_cannot_overwrite_source: "Cannot overwrite the currently open source file",
    err_invalid_trim_bounds: "Invalid trim range",
    err_trim_too_short: "Selected segment is too short",
    err_ffmpeg_missing: "ffmpeg.exe not found. Place ffmpeg.exe next to the player or add it to PATH.",
    err_ffmpeg_spawn: "Failed to launch ffmpeg",
    err_ffmpeg_wait: "Failed waiting for ffmpeg",
    err_ffmpeg_exit_code: "ffmpeg exited with error",
    err_save_failed: "Save failed",
    err_mpv_missing_win: "libmpv-2.dll not found. Place libmpv-2.dll (mpv-2.dll) next to the player or in lib\\.",
    err_mpv_missing_unix: "libmpv.so.2 not found",
    err_mpv_create: "Failed to create libmpv instance",
    err_mpv_init: "Failed to initialize libmpv",
    err_mpv_gl: "Failed to create libmpv OpenGL context",
    err_mpv_protocol: "Failed to register unlocked:// protocol",
    err_playback: "Playback error",
};

static STR_UK: Strings = Strings {
    drop_prompt_title: "Перетягніть відеофайл сюди",
    drop_prompt_sub: "або натисніть, щоб відкрити",
    drop_overlay_label: "Відпустіть, щоб відкрити",
    init_error_title: "Помилка ініціалізації плеєра",

    tip_minimize: "Згорнути",
    tip_maximize: "Розгорнути",
    tip_restore: "Відновити",
    tip_close: "Закрити",
    tip_mute: "Вимкнути звук",
    tip_unmute: "Увімкнути звук",
    tip_back_10: "Назад на 10 с",
    tip_fwd_10: "Вперед на 10 с",
    tip_play: "Відтворити",
    tip_pause: "Пауза",
    tip_trim: "Обрізати",
    tip_delete: "Видалити в кошик",
    tip_fs_enter: "На весь екран",
    tip_fs_exit: "Вийти з повноекранного режиму",
    tip_prev_video: "Попереднє відео",
    tip_next_video: "Наступне відео",

    btn_save_as: "Зберегти як",
    btn_cancel: "Скасувати",
    btn_delete: "Видалити",
    confirm_delete_title: "Перемістити файл у кошик?",
    filter_videos: "Відео",
    filter_all_files: "Усі файли",

    toast_saved_prefix: "Збережено",
    toast_trim_cancelled: "Збереження скасовано",
    toast_deleted_prefix: "Переміщено в кошик",
    err_recycle_bin_unavailable: "Кошик недоступний для цього диска",
    err_delete_failed: "Не вдалося перемістити файл у кошик",
    err_file_not_found: "Файл не знайдено",
    err_open_failed: "Не вдалося відкрити файл",
    err_cannot_overwrite_source: "Не можна перезаписати відкритий вихідний файл",
    err_invalid_trim_bounds: "Некоректні межі обрізки",
    err_trim_too_short: "Вибраний фрагмент занадто короткий",
    err_ffmpeg_missing: "Не знайдено ffmpeg.exe. Помістіть ffmpeg.exe поруч із плеєром або додайте в PATH.",
    err_ffmpeg_spawn: "Не вдалося запустити ffmpeg",
    err_ffmpeg_wait: "Помилка очікування ffmpeg",
    err_ffmpeg_exit_code: "ffmpeg завершився з помилкою",
    err_save_failed: "Помилка збереження",
    err_mpv_missing_win: "Не знайдено libmpv-2.dll. Помістіть libmpv-2.dll (mpv-2.dll) поруч із плеєром або в папку lib\\.",
    err_mpv_missing_unix: "Не знайдено бібліотеку libmpv.so.2",
    err_mpv_create: "Не вдалося створити екземпляр libmpv",
    err_mpv_init: "Помилка ініціалізації libmpv",
    err_mpv_gl: "Не вдалося створити OpenGL-контекст libmpv",
    err_mpv_protocol: "Помилка реєстрації протоколу unlocked://",
    err_playback: "Помилка відтворення",
};

static STR_RU: Strings = Strings {
    drop_prompt_title: "Перетащите видеофайл сюда",
    drop_prompt_sub: "или нажмите, чтобы открыть",
    drop_overlay_label: "Отпустите, чтобы открыть",
    init_error_title: "Ошибка инициализации плеера",

    tip_minimize: "Свернуть",
    tip_maximize: "Развернуть",
    tip_restore: "Восстановить",
    tip_close: "Закрыть",
    tip_mute: "Отключить звук",
    tip_unmute: "Включить звук",
    tip_back_10: "Назад на 10 сек",
    tip_fwd_10: "Вперёд на 10 сек",
    tip_play: "Воспроизвести",
    tip_pause: "Пауза",
    tip_trim: "Обрезать",
    tip_delete: "Удалить в корзину",
    tip_fs_enter: "Полноэкранный режим",
    tip_fs_exit: "Выйти из полноэкранного режима",
    tip_prev_video: "Предыдущее видео",
    tip_next_video: "Следующее видео",

    btn_save_as: "Сохранить как",
    btn_cancel: "Отмена",
    btn_delete: "Удалить",
    confirm_delete_title: "Переместить файл в корзину?",
    filter_videos: "Видео",
    filter_all_files: "Все файлы",

    toast_saved_prefix: "Сохранено",
    toast_trim_cancelled: "Сохранение отменено",
    toast_deleted_prefix: "Перемещено в корзину",
    err_recycle_bin_unavailable: "Корзина недоступна для этого диска",
    err_delete_failed: "Не удалось переместить файл в корзину",
    err_file_not_found: "Файл не найден",
    err_open_failed: "Не удалось открыть файл",
    err_cannot_overwrite_source: "Нельзя перезаписать исходный открытый файл",
    err_invalid_trim_bounds: "Некорректные границы обрезки",
    err_trim_too_short: "Выбранный фрагмент слишком короткий",
    err_ffmpeg_missing: "Не найден ffmpeg.exe. Поместите ffmpeg.exe рядом с плеером или добавьте в PATH.",
    err_ffmpeg_spawn: "Не удалось запустить ffmpeg",
    err_ffmpeg_wait: "Ошибка ожидания ffmpeg",
    err_ffmpeg_exit_code: "ffmpeg завершился с ошибкой",
    err_save_failed: "Ошибка сохранения",
    err_mpv_missing_win: "Не найден libmpv-2.dll. Поместите libmpv-2.dll (mpv-2.dll) рядом с плеером или в папку lib\\.",
    err_mpv_missing_unix: "Не найдена библиотека libmpv.so.2",
    err_mpv_create: "Не удалось создать экземпляр libmpv",
    err_mpv_init: "Ошибка инициализации libmpv",
    err_mpv_gl: "Не удалось создать OpenGL контекст libmpv",
    err_mpv_protocol: "Ошибка регистрации протокола unlocked://",
    err_playback: "Ошибка воспроизведения",
};

static STR_DE: Strings = Strings {
    drop_prompt_title: "Videodatei hier ablegen",
    drop_prompt_sub: "oder zum Öffnen klicken",
    drop_overlay_label: "Zum Öffnen loslassen",
    init_error_title: "Initialisierungsfehler des Players",

    tip_minimize: "Minimieren",
    tip_maximize: "Maximieren",
    tip_restore: "Wiederherstellen",
    tip_close: "Schließen",
    tip_mute: "Stummschalten",
    tip_unmute: "Ton einschalten",
    tip_back_10: "10 Sek. zurück",
    tip_fwd_10: "10 Sek. vor",
    tip_play: "Wiedergeben",
    tip_pause: "Pause",
    tip_trim: "Zuschneiden",
    tip_delete: "In den Papierkorb verschieben",
    tip_fs_enter: "Vollbild",
    tip_fs_exit: "Vollbild beenden",
    tip_prev_video: "Vorheriges Video",
    tip_next_video: "Nächstes Video",

    btn_save_as: "Speichern unter",
    btn_cancel: "Abbrechen",
    btn_delete: "Löschen",
    confirm_delete_title: "Datei in den Papierkorb verschieben?",
    filter_videos: "Videos",
    filter_all_files: "Alle Dateien",

    toast_saved_prefix: "Gespeichert",
    toast_trim_cancelled: "Speichern abgebrochen",
    toast_deleted_prefix: "In den Papierkorb verschoben",
    err_recycle_bin_unavailable: "Papierkorb ist für dieses Laufwerk nicht verfügbar",
    err_delete_failed: "Datei konnte nicht in den Papierkorb verschoben werden",
    err_file_not_found: "Datei nicht gefunden",
    err_open_failed: "Datei konnte nicht geöffnet werden",
    err_cannot_overwrite_source: "Geöffnete Quelldatei kann nicht überschrieben werden",
    err_invalid_trim_bounds: "Ungültiger Schnittbereich",
    err_trim_too_short: "Ausgewählter Abschnitt ist zu kurz",
    err_ffmpeg_missing: "ffmpeg.exe nicht gefunden. Legen Sie ffmpeg.exe neben den Player oder in PATH.",
    err_ffmpeg_spawn: "ffmpeg konnte nicht gestartet werden",
    err_ffmpeg_wait: "Fehler beim Warten auf ffmpeg",
    err_ffmpeg_exit_code: "ffmpeg mit Fehler beendet",
    err_save_failed: "Speichern fehlgeschlagen",
    err_mpv_missing_win: "libmpv-2.dll nicht gefunden. Legen Sie libmpv-2.dll (mpv-2.dll) neben den Player oder in lib\\.",
    err_mpv_missing_unix: "libmpv.so.2 nicht gefunden",
    err_mpv_create: "libmpv-Instanz konnte nicht erstellt werden",
    err_mpv_init: "libmpv-Initialisierung fehlgeschlagen",
    err_mpv_gl: "libmpv OpenGL-Kontext konnte nicht erstellt werden",
    err_mpv_protocol: "unlocked://-Protokoll konnte nicht registriert werden",
    err_playback: "Wiedergabefehler",
};

static STR_FR: Strings = Strings {
    drop_prompt_title: "Déposez un fichier vidéo ici",
    drop_prompt_sub: "ou cliquez pour ouvrir",
    drop_overlay_label: "Relâchez pour ouvrir",
    init_error_title: "Erreur d'initialisation du lecteur",

    tip_minimize: "Réduire",
    tip_maximize: "Agrandir",
    tip_restore: "Restaurer",
    tip_close: "Fermer",
    tip_mute: "Couper le son",
    tip_unmute: "Activer le son",
    tip_back_10: "Reculer de 10 s",
    tip_fwd_10: "Avancer de 10 s",
    tip_play: "Lecture",
    tip_pause: "Pause",
    tip_trim: "Rogner",
    tip_delete: "Mettre à la corbeille",
    tip_fs_enter: "Plein écran",
    tip_fs_exit: "Quitter le plein écran",
    tip_prev_video: "Vidéo précédente",
    tip_next_video: "Vidéo suivante",

    btn_save_as: "Enregistrer sous",
    btn_cancel: "Annuler",
    btn_delete: "Supprimer",
    confirm_delete_title: "Déplacer le fichier vers la corbeille ?",
    filter_videos: "Vidéos",
    filter_all_files: "Tous les fichiers",

    toast_saved_prefix: "Enregistré",
    toast_trim_cancelled: "Enregistrement annulé",
    toast_deleted_prefix: "Placé dans la corbeille",
    err_recycle_bin_unavailable: "La corbeille n'est pas disponible sur ce lecteur",
    err_delete_failed: "Impossible de déplacer le fichier vers la corbeille",
    err_file_not_found: "Fichier introuvable",
    err_open_failed: "Impossible d'ouvrir le fichier",
    err_cannot_overwrite_source: "Impossible d'écraser le fichier source ouvert",
    err_invalid_trim_bounds: "Plage de rognage invalide",
    err_trim_too_short: "Le segment sélectionné est trop court",
    err_ffmpeg_missing: "ffmpeg.exe introuvable. Placez ffmpeg.exe à côté du lecteur ou dans PATH.",
    err_ffmpeg_spawn: "Impossible de lancer ffmpeg",
    err_ffmpeg_wait: "Erreur en attendant ffmpeg",
    err_ffmpeg_exit_code: "ffmpeg s'est terminé avec une erreur",
    err_save_failed: "Échec de l'enregistrement",
    err_mpv_missing_win: "libmpv-2.dll introuvable. Placez libmpv-2.dll (mpv-2.dll) à côté du lecteur ou dans lib\\.",
    err_mpv_missing_unix: "libmpv.so.2 introuvable",
    err_mpv_create: "Impossible de créer l'instance libmpv",
    err_mpv_init: "Échec de l'initialisation de libmpv",
    err_mpv_gl: "Impossible de créer le contexte OpenGL libmpv",
    err_mpv_protocol: "Échec d'enregistrement du protocole unlocked://",
    err_playback: "Erreur de lecture",
};

static STR_ES: Strings = Strings {
    drop_prompt_title: "Arrastra un archivo de video aquí",
    drop_prompt_sub: "o haz clic para abrir",
    drop_overlay_label: "Suelta para abrir",
    init_error_title: "Error al iniciar el reproductor",

    tip_minimize: "Minimizar",
    tip_maximize: "Maximizar",
    tip_restore: "Restaurar",
    tip_close: "Cerrar",
    tip_mute: "Silenciar",
    tip_unmute: "Activar sonido",
    tip_back_10: "Retroceder 10 s",
    tip_fwd_10: "Avanzar 10 s",
    tip_play: "Reproducir",
    tip_pause: "Pausar",
    tip_trim: "Recortar",
    tip_delete: "Mover a la papelera",
    tip_fs_enter: "Pantalla completa",
    tip_fs_exit: "Salir de pantalla completa",
    tip_prev_video: "Video anterior",
    tip_next_video: "Video siguiente",

    btn_save_as: "Guardar como",
    btn_cancel: "Cancelar",
    btn_delete: "Eliminar",
    confirm_delete_title: "¿Mover archivo a la papelera?",
    filter_videos: "Videos",
    filter_all_files: "Todos los archivos",

    toast_saved_prefix: "Guardado",
    toast_trim_cancelled: "Guardado cancelado",
    toast_deleted_prefix: "Movido a la papelera",
    err_recycle_bin_unavailable: "La papelera no está disponible para esta unidad",
    err_delete_failed: "No se pudo mover el archivo a la papelera",
    err_file_not_found: "Archivo no encontrado",
    err_open_failed: "No se pudo abrir el archivo",
    err_cannot_overwrite_source: "No se puede sobrescribir el archivo de origen abierto",
    err_invalid_trim_bounds: "Rango de recorte no válido",
    err_trim_too_short: "El segmento seleccionado es demasiado corto",
    err_ffmpeg_missing: "No se encontró ffmpeg.exe. Coloca ffmpeg.exe junto al reproductor o en PATH.",
    err_ffmpeg_spawn: "No se pudo iniciar ffmpeg",
    err_ffmpeg_wait: "Error al esperar a ffmpeg",
    err_ffmpeg_exit_code: "ffmpeg finalizó con error",
    err_save_failed: "Error al guardar",
    err_mpv_missing_win: "No se encontró libmpv-2.dll. Coloca libmpv-2.dll (mpv-2.dll) junto al reproductor o en lib\\.",
    err_mpv_missing_unix: "No se encontró libmpv.so.2",
    err_mpv_create: "No se pudo crear la instancia de libmpv",
    err_mpv_init: "Error al inicializar libmpv",
    err_mpv_gl: "No se pudo crear el contexto OpenGL de libmpv",
    err_mpv_protocol: "Error al registrar el protocolo unlocked://",
    err_playback: "Error de reproducción",
};

static STR_PL: Strings = Strings {
    drop_prompt_title: "Upuść plik wideo tutaj",
    drop_prompt_sub: "lub kliknij, aby otworzyć",
    drop_overlay_label: "Upuść, aby otworzyć",
    init_error_title: "Błąd inicjalizacji odtwarzacza",

    tip_minimize: "Minimalizuj",
    tip_maximize: "Maksymalizuj",
    tip_restore: "Przywróć",
    tip_close: "Zamknij",
    tip_mute: "Wycisz",
    tip_unmute: "Wyłącz wyciszenie",
    tip_back_10: "Cofnij o 10 s",
    tip_fwd_10: "Przewiń o 10 s",
    tip_play: "Odtwórz",
    tip_pause: "Wstrzymaj",
    tip_trim: "Przytnij",
    tip_delete: "Przenieś do Kosza",
    tip_fs_enter: "Pełny ekran",
    tip_fs_exit: "Zamknij pełny ekran",
    tip_prev_video: "Poprzednie wideo",
    tip_next_video: "Następne wideo",

    btn_save_as: "Zapisz jako",
    btn_cancel: "Anuluj",
    btn_delete: "Usuń",
    confirm_delete_title: "Przenieść plik do Kosza?",
    filter_videos: "Wideo",
    filter_all_files: "Wszystkie pliki",

    toast_saved_prefix: "Zapisano",
    toast_trim_cancelled: "Anulowano zapisywanie",
    toast_deleted_prefix: "Przeniesiono do Kosza",
    err_recycle_bin_unavailable: "Kosz nie jest dostępny na tym dysku",
    err_delete_failed: "Nie udało się przenieść pliku do Kosza",
    err_file_not_found: "Nie znaleziono pliku",
    err_open_failed: "Nie udało się otworzyć pliku",
    err_cannot_overwrite_source: "Nie można nadpisać otwartego pliku źródłowego",
    err_invalid_trim_bounds: "Nieprawidłowy zakres przycinania",
    err_trim_too_short: "Wybrany fragment jest za krótki",
    err_ffmpeg_missing: "Nie znaleziono ffmpeg.exe. Umieść ffmpeg.exe obok odtwarzacza lub w PATH.",
    err_ffmpeg_spawn: "Nie udało się uruchomić ffmpeg",
    err_ffmpeg_wait: "Błąd oczekiwania na ffmpeg",
    err_ffmpeg_exit_code: "ffmpeg zakończył się błędem",
    err_save_failed: "Błąd zapisywania",
    err_mpv_missing_win: "Nie znaleziono libmpv-2.dll. Umieść libmpv-2.dll (mpv-2.dll) obok odtwarzacza lub w lib\\.",
    err_mpv_missing_unix: "Nie znaleziono libmpv.so.2",
    err_mpv_create: "Nie udało się utworzyć instancji libmpv",
    err_mpv_init: "Błąd inicjalizacji libmpv",
    err_mpv_gl: "Nie udało się utworzyć kontekstu OpenGL libmpv",
    err_mpv_protocol: "Błąd rejestracji protokołu unlocked://",
    err_playback: "Błąd odtwarzania",
};

static STR_IT: Strings = Strings {
    drop_prompt_title: "Trascina qui un file video",
    drop_prompt_sub: "o fai clic per aprire",
    drop_overlay_label: "Rilascia per aprire",
    init_error_title: "Errore di inizializzazione del lettore",

    tip_minimize: "Riduci a icona",
    tip_maximize: "Ingrandisci",
    tip_restore: "Ripristina",
    tip_close: "Chiudi",
    tip_mute: "Disattiva audio",
    tip_unmute: "Attiva audio",
    tip_back_10: "Indietro di 10 s",
    tip_fwd_10: "Avanti di 10 s",
    tip_play: "Riproduci",
    tip_pause: "Pausa",
    tip_trim: "Taglia",
    tip_delete: "Sposta nel Cestino",
    tip_fs_enter: "Schermo intero",
    tip_fs_exit: "Esci da schermo intero",
    tip_prev_video: "Video precedente",
    tip_next_video: "Video successivo",

    btn_save_as: "Salva con nome",
    btn_cancel: "Annulla",
    btn_delete: "Elimina",
    confirm_delete_title: "Spostare il file nel Cestino?",
    filter_videos: "Video",
    filter_all_files: "Tutti i file",

    toast_saved_prefix: "Salvato",
    toast_trim_cancelled: "Salvataggio annullato",
    toast_deleted_prefix: "Spostato nel Cestino",
    err_recycle_bin_unavailable: "Il Cestino non è disponibile per questa unità",
    err_delete_failed: "Impossibile spostare il file nel Cestino",
    err_file_not_found: "File non trovato",
    err_open_failed: "Impossibile aprire il file",
    err_cannot_overwrite_source: "Impossibile sovrascrivere il file sorgente aperto",
    err_invalid_trim_bounds: "Intervallo di taglio non valido",
    err_trim_too_short: "Il segmento selezionato è troppo breve",
    err_ffmpeg_missing: "ffmpeg.exe non trovato. Posiziona ffmpeg.exe accanto al lettore o nel PATH.",
    err_ffmpeg_spawn: "Impossibile avviare ffmpeg",
    err_ffmpeg_wait: "Errore durante l'attesa di ffmpeg",
    err_ffmpeg_exit_code: "ffmpeg terminato con errore",
    err_save_failed: "Errore di salvataggio",
    err_mpv_missing_win: "libmpv-2.dll non trovato. Posiziona libmpv-2.dll (mpv-2.dll) accanto al lettore o in lib\\.",
    err_mpv_missing_unix: "libmpv.so.2 non trovato",
    err_mpv_create: "Impossibile creare l'istanza libmpv",
    err_mpv_init: "Errore di inizializzazione libmpv",
    err_mpv_gl: "Impossibile creare il contesto OpenGL libmpv",
    err_mpv_protocol: "Errore nella registrazione del protocollo unlocked://",
    err_playback: "Errore di riproduzione",
};

static STR_PT: Strings = Strings {
    drop_prompt_title: "Arraste um arquivo de vídeo aqui",
    drop_prompt_sub: "ou clique para abrir",
    drop_overlay_label: "Solte para abrir",
    init_error_title: "Erro ao inicializar o reprodutor",

    tip_minimize: "Minimizar",
    tip_maximize: "Maximizar",
    tip_restore: "Restaurar",
    tip_close: "Fechar",
    tip_mute: "Silenciar",
    tip_unmute: "Ativar som",
    tip_back_10: "Voltar 10 s",
    tip_fwd_10: "Avançar 10 s",
    tip_play: "Reproduzir",
    tip_pause: "Pausar",
    tip_trim: "Cortar",
    tip_delete: "Mover para a Lixeira",
    tip_fs_enter: "Tela cheia",
    tip_fs_exit: "Sair da tela cheia",
    tip_prev_video: "Vídeo anterior",
    tip_next_video: "Próximo vídeo",

    btn_save_as: "Salvar como",
    btn_cancel: "Cancelar",
    btn_delete: "Excluir",
    confirm_delete_title: "Mover arquivo para a Lixeira?",
    filter_videos: "Vídeos",
    filter_all_files: "Todos os arquivos",

    toast_saved_prefix: "Salvo",
    toast_trim_cancelled: "Salvamento cancelado",
    toast_deleted_prefix: "Movido para a Lixeira",
    err_recycle_bin_unavailable: "A Lixeira não está disponível para esta unidade",
    err_delete_failed: "Falha ao mover arquivo para a Lixeira",
    err_file_not_found: "Arquivo não encontrado",
    err_open_failed: "Falha ao abrir arquivo",
    err_cannot_overwrite_source: "Não é possível sobrescrever o arquivo de origem aberto",
    err_invalid_trim_bounds: "Intervalo de corte inválido",
    err_trim_too_short: "O segmento selecionado é muito curto",
    err_ffmpeg_missing: "ffmpeg.exe não encontrado. Coloque ffmpeg.exe ao lado do reprodutor ou no PATH.",
    err_ffmpeg_spawn: "Falha ao iniciar o ffmpeg",
    err_ffmpeg_wait: "Erro ao aguardar o ffmpeg",
    err_ffmpeg_exit_code: "ffmpeg terminou com erro",
    err_save_failed: "Falha ao salvar",
    err_mpv_missing_win: "libmpv-2.dll não encontrada. Coloque libmpv-2.dll (mpv-2.dll) ao lado do reprodutor ou em lib\\.",
    err_mpv_missing_unix: "libmpv.so.2 não encontrada",
    err_mpv_create: "Falha ao criar instância libmpv",
    err_mpv_init: "Falha ao inicializar libmpv",
    err_mpv_gl: "Falha ao criar contexto OpenGL do libmpv",
    err_mpv_protocol: "Falha ao registrar protocolo unlocked://",
    err_playback: "Erro de reprodução",
};

static STR_TR: Strings = Strings {
    drop_prompt_title: "Bir video dosyasını buraya bırakın",
    drop_prompt_sub: "veya açmak için tıklayın",
    drop_overlay_label: "Açmak için bırakın",
    init_error_title: "Oynatıcı başlatma hatası",

    tip_minimize: "Simge durumuna küçült",
    tip_maximize: "Ekranı kapla",
    tip_restore: "Önceki boyut",
    tip_close: "Kapat",
    tip_mute: "Sesi kapat",
    tip_unmute: "Sesi aç",
    tip_back_10: "10 sn geri",
    tip_fwd_10: "10 sn ileri",
    tip_play: "Oynat",
    tip_pause: "Duraklat",
    tip_trim: "Kırp",
    tip_delete: "Geri Dönüşüm Kutusuna taşı",
    tip_fs_enter: "Tam ekran",
    tip_fs_exit: "Tam ekrandan çık",
    tip_prev_video: "Önceki video",
    tip_next_video: "Sonraki video",

    btn_save_as: "Farklı kaydet",
    btn_cancel: "İptal",
    btn_delete: "Sil",
    confirm_delete_title: "Dosya Geri Dönüşüm Kutusuna taşınsın mı?",
    filter_videos: "Videolar",
    filter_all_files: "Tüm dosyalar",

    toast_saved_prefix: "Kaydedildi",
    toast_trim_cancelled: "Kaydetme iptal edildi",
    toast_deleted_prefix: "Geri Dönüşüm Kutusuna taşındı",
    err_recycle_bin_unavailable: "Bu sürücüde Geri Dönüşüm Kutusu kullanılamıyor",
    err_delete_failed: "Dosya Geri Dönüşüm Kutusuna taşınamadı",
    err_file_not_found: "Dosya bulunamadı",
    err_open_failed: "Dosya açılamadı",
    err_cannot_overwrite_source: "Açık kaynak dosyanın üzerine yazılamaz",
    err_invalid_trim_bounds: "Geçersiz kırpma aralığı",
    err_trim_too_short: "Seçilen bölüm çok kısa",
    err_ffmpeg_missing: "ffmpeg.exe bulunamadı. ffmpeg.exe dosyasını oynatıcının yanına veya PATH'e koyun.",
    err_ffmpeg_spawn: "ffmpeg başlatılamadı",
    err_ffmpeg_wait: "ffmpeg beklenirken hata oluştu",
    err_ffmpeg_exit_code: "ffmpeg hatayla sonlandı",
    err_save_failed: "Kaydetme hatası",
    err_mpv_missing_win: "libmpv-2.dll bulunamadı. libmpv-2.dll (mpv-2.dll) dosyasını oynatıcının yanına veya lib\\ klasörüne koyun.",
    err_mpv_missing_unix: "libmpv.so.2 bulunamadı",
    err_mpv_create: "libmpv örneği oluşturulamadı",
    err_mpv_init: "libmpv başlatılamadı",
    err_mpv_gl: "libmpv OpenGL bağlamı oluşturulamadı",
    err_mpv_protocol: "unlocked:// protokolü kaydedilemedi",
    err_playback: "Oynatma hatası",
};

static STR_ZH: Strings = Strings {
    drop_prompt_title: "将视频文件拖放到此处",
    drop_prompt_sub: "或点击打开",
    drop_overlay_label: "松开以打开",
    init_error_title: "播放器初始化失败",

    tip_minimize: "最小化",
    tip_maximize: "最大化",
    tip_restore: "还原",
    tip_close: "关闭",
    tip_mute: "静音",
    tip_unmute: "取消静音",
    tip_back_10: "后退 10 秒",
    tip_fwd_10: "前进 10 秒",
    tip_play: "播放",
    tip_pause: "暂停",
    tip_trim: "剪辑",
    tip_delete: "移至回收站",
    tip_fs_enter: "全屏",
    tip_fs_exit: "退出全屏",
    tip_prev_video: "上一个视频",
    tip_next_video: "下一个视频",

    btn_save_as: "另存为",
    btn_cancel: "取消",
    btn_delete: "删除",
    confirm_delete_title: "将文件移至回收站？",
    filter_videos: "视频",
    filter_all_files: "所有文件",

    toast_saved_prefix: "已保存",
    toast_trim_cancelled: "已取消保存",
    toast_deleted_prefix: "已移至回收站",
    err_recycle_bin_unavailable: "此驱动器不支持回收站",
    err_delete_failed: "无法将文件移至回收站",
    err_file_not_found: "找不到文件",
    err_open_failed: "无法打开文件",
    err_cannot_overwrite_source: "无法覆盖当前打开的源文件",
    err_invalid_trim_bounds: "无效的剪辑范围",
    err_trim_too_short: "选定片段过短",
    err_ffmpeg_missing: "未找到 ffmpeg.exe。请将 ffmpeg.exe 放在播放器旁或添加到 PATH。",
    err_ffmpeg_spawn: "无法启动 ffmpeg",
    err_ffmpeg_wait: "等待 ffmpeg 出错",
    err_ffmpeg_exit_code: "ffmpeg 退出出错",
    err_save_failed: "保存失败",
    err_mpv_missing_win: "未找到 libmpv-2.dll。请将 libmpv-2.dll (mpv-2.dll) 放在播放器旁或 lib\\ 目录。",
    err_mpv_missing_unix: "未找到 libmpv.so.2",
    err_mpv_create: "无法创建 libmpv 实例",
    err_mpv_init: "libmpv 初始化失败",
    err_mpv_gl: "无法创建 libmpv OpenGL 上下文",
    err_mpv_protocol: "注册 unlocked:// 协议失败",
    err_playback: "播放错误",
};

static STR_JA: Strings = Strings {
    drop_prompt_title: "動画ファイルをここにドロップ",
    drop_prompt_sub: "またはクリックして開く",
    drop_overlay_label: "ドロップして開く",
    init_error_title: "プレーヤーの初期化エラー",

    tip_minimize: "最小化",
    tip_maximize: "最大化",
    tip_restore: "元に戻す",
    tip_close: "閉じる",
    tip_mute: "ミュート",
    tip_unmute: "ミュート解除",
    tip_back_10: "10秒戻る",
    tip_fwd_10: "10秒進む",
    tip_play: "再生",
    tip_pause: "一時停止",
    tip_trim: "トリミング",
    tip_delete: "ごみ箱へ移動",
    tip_fs_enter: "全画面表示",
    tip_fs_exit: "全画面表示を終了",
    tip_prev_video: "前の動画",
    tip_next_video: "次の動画",

    btn_save_as: "名前を付けて保存",
    btn_cancel: "キャンセル",
    btn_delete: "削除",
    confirm_delete_title: "ファイルをごみ箱へ移動しますか？",
    filter_videos: "動画",
    filter_all_files: "すべてのファイル",

    toast_saved_prefix: "保存しました",
    toast_trim_cancelled: "保存をキャンセルしました",
    toast_deleted_prefix: "ごみ箱へ移動しました",
    err_recycle_bin_unavailable: "このドライブではごみ箱を使用できません",
    err_delete_failed: "ファイルをごみ箱へ移動できませんでした",
    err_file_not_found: "ファイルが見つかりません",
    err_open_failed: "ファイルを開けませんでした",
    err_cannot_overwrite_source: "開いている元のファイルは上書きできません",
    err_invalid_trim_bounds: "無効なトリミング範囲",
    err_trim_too_short: "選択範囲が短すぎます",
    err_ffmpeg_missing: "ffmpeg.exe が見つかりません。プレーヤーと同じフォルダか PATH に配置してください。",
    err_ffmpeg_spawn: "ffmpeg の起動に失敗しました",
    err_ffmpeg_wait: "ffmpeg の待機中にエラーが発生しました",
    err_ffmpeg_exit_code: "ffmpeg がエラーで終了しました",
    err_save_failed: "保存エラー",
    err_mpv_missing_win: "libmpv-2.dll が見つかりません。プレーヤーの隣または lib\\ に配置してください。",
    err_mpv_missing_unix: "libmpv.so.2 が見つかりません",
    err_mpv_create: "libmpv インスタンスの作成に失敗しました",
    err_mpv_init: "libmpv の初期化に失敗しました",
    err_mpv_gl: "libmpv OpenGL コンテキストの作成に失敗しました",
    err_mpv_protocol: "unlocked:// プロトコルの登録に失敗しました",
    err_playback: "再生エラー",
};

static STR_KO: Strings = Strings {
    drop_prompt_title: "동영상 파일을 여기에 놓으세요",
    drop_prompt_sub: "또는 클릭하여 열기",
    drop_overlay_label: "놓아서 열기",
    init_error_title: "플레이어 초기화 오류",

    tip_minimize: "최소화",
    tip_maximize: "최대화",
    tip_restore: "복원",
    tip_close: "닫기",
    tip_mute: "음소거",
    tip_unmute: "음소거 해제",
    tip_back_10: "10초 뒤로",
    tip_fwd_10: "10초 앞으로",
    tip_play: "재생",
    tip_pause: "일시 중지",
    tip_trim: "자르기",
    tip_delete: "휴지통으로 이동",
    tip_fs_enter: "전체 화면",
    tip_fs_exit: "전체 화면 종료",
    tip_prev_video: "이전 동영상",
    tip_next_video: "다음 동영상",

    btn_save_as: "다른 이름으로 저장",
    btn_cancel: "취소",
    btn_delete: "삭제",
    confirm_delete_title: "파일을 휴지통으로 이동할까요?",
    filter_videos: "동영상",
    filter_all_files: "모든 파일",

    toast_saved_prefix: "저장됨",
    toast_trim_cancelled: "저장이 취소되었습니다",
    toast_deleted_prefix: "휴지통으로 이동됨",
    err_recycle_bin_unavailable: "이 드라이브에서는 휴지통을 사용할 수 없습니다",
    err_delete_failed: "파일을 휴지통으로 이동하지 못했습니다",
    err_file_not_found: "파일을 찾을 수 없습니다",
    err_open_failed: "파일을 열지 못했습니다",
    err_cannot_overwrite_source: "열려 있는 원본 파일을 덮어쓸 수 없습니다",
    err_invalid_trim_bounds: "잘못된 자르기 범위",
    err_trim_too_short: "선택한 구간이 너무 짧습니다",
    err_ffmpeg_missing: "ffmpeg.exe를 찾을 수 없습니다. 플레이어 옆이나 PATH에 ffmpeg.exe를 두세요.",
    err_ffmpeg_spawn: "ffmpeg를 실행하지 못했습니다",
    err_ffmpeg_wait: "ffmpeg 대기 중 오류가 발생했습니다",
    err_ffmpeg_exit_code: "ffmpeg가 오류로 종료되었습니다",
    err_save_failed: "저장 실패",
    err_mpv_missing_win: "libmpv-2.dll을 찾을 수 없습니다. 플레이어 옆이나 lib\\ 폴더에 두세요.",
    err_mpv_missing_unix: "libmpv.so.2를 찾을 수 없습니다",
    err_mpv_create: "libmpv 인스턴스를 만들지 못했습니다",
    err_mpv_init: "libmpv 초기화 실패",
    err_mpv_gl: "libmpv OpenGL 컨텍스트를 만들지 못했습니다",
    err_mpv_protocol: "unlocked:// 프로토콜 등록 실패",
    err_playback: "재생 오류",
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_various_locale_formats() {
        assert_eq!(Lang::from_locale_str("uk-UA"), Some(Lang::Uk));
        assert_eq!(Lang::from_locale_str("ru_RU.UTF-8"), Some(Lang::Ru));
        assert_eq!(Lang::from_locale_str("en_US"), Some(Lang::En));
        assert_eq!(Lang::from_locale_str("zh-Hans-CN"), Some(Lang::Zh));
        assert_eq!(Lang::from_locale_str("ja_JP.UTF-8"), Some(Lang::Ja));
        assert_eq!(Lang::from_locale_str("ko-KR"), Some(Lang::Ko));
        assert_eq!(Lang::from_locale_str("de-DE"), Some(Lang::De));
        assert_eq!(Lang::from_locale_str("pl_PL"), Some(Lang::Pl));
        assert_eq!(Lang::from_locale_str("C"), None);
        assert_eq!(Lang::from_locale_str("POSIX"), None);
        assert_eq!(Lang::from_locale_str("xx-YY"), None);
    }

    #[test]
    fn maps_windows_langids_accurately() {
        assert_eq!(Lang::from_win32_langid(0x0422), Some(Lang::Uk));
        assert_eq!(Lang::from_win32_langid(0x0419), Some(Lang::Ru));
        assert_eq!(Lang::from_win32_langid(0x0409), Some(Lang::En));
        assert_eq!(Lang::from_win32_langid(0x0804), Some(Lang::Zh));
        assert_eq!(Lang::from_win32_langid(0x0411), Some(Lang::Ja));
        assert_eq!(Lang::from_win32_langid(0x0412), Some(Lang::Ko));
        assert_eq!(Lang::from_win32_langid(0x0415), Some(Lang::Pl));
        assert_eq!(Lang::from_win32_langid(0x041F), Some(Lang::Tr));
    }

    #[test]
    fn all_languages_have_non_empty_strings() {
        for lang in [
            Lang::En,
            Lang::Uk,
            Lang::Ru,
            Lang::De,
            Lang::Fr,
            Lang::Es,
            Lang::Pl,
            Lang::It,
            Lang::Pt,
            Lang::Tr,
            Lang::Zh,
            Lang::Ja,
            Lang::Ko,
        ] {
            let s = strings_for(lang);
            assert!(!s.drop_prompt_title.is_empty());
            assert!(!s.btn_save_as.is_empty());
            assert!(!s.btn_cancel.is_empty());
            assert!(!s.btn_delete.is_empty());
            assert!(!s.confirm_delete_title.is_empty());
            assert!(!s.tip_delete.is_empty());
            assert!(!s.tip_play.is_empty());
            assert!(!s.toast_saved_prefix.is_empty());
            assert!(!s.toast_deleted_prefix.is_empty());
        }
    }
}
