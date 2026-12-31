export type Lang = "ru" | "en";

const STORAGE_KEY = "sonora_lang";

const RU = {
  "common.unknownArtist": "Неизвестный исполнитель",
  "common.close": "Закрыть",
  "common.closeEsc": "Закрыть (Esc)",

  "tabs.ariaLabel": "Разделы",
  "tabs.library": "Библиотека",
  "tabs.playlists": "Плейлисты",
  "tabs.recommendations": "Рекомендации",
  "lang.toggleTooltip": "Переключить язык интерфейса (RU / EN)",

  "col.title": "Название",
  "col.artist": "Исполнитель",
  "col.album": "Альбом",
  "col.duration": "Время",
  "col.statsTooltip": "Прослушивания / Пропуски",
  "col.reason": "Почему рекомендовано",
  "col.score": "Оценка",

  "library.searchPlaceholder": "Поиск по названию, артисту, альбому…",
  "library.resolveTags": "Распознать теги ({count})",
  "library.resolving": "Распознавание…",
  "library.addFolder": "+ Добавить папку",
  "library.scanning": "Сканирование…",
  "library.emptyTitle": "Библиотека пуста",
  "library.emptyDesc":
    "Добавьте папку с локальными аудиофайлами (MP3, FLAC, OGG, WAV), чтобы считать теги, обложки и начать слушать музыку.",
  "library.noMatchTitle": "Ничего не найдено",
  "library.noMatchDesc": "По запросу «{query}» треков нет.",
  "library.showing": "Показано {shown} из {total}",
  "library.noPlaylistsYet": "Сначала создайте плейлист",
  "library.addToPlaylist": "Добавить в плейлист",
  "library.removeTrack": "Удалить из библиотеки",

  "playlists.newPlaceholder": "Новый плейлист…",
  "playlists.create": "Создать",
  "playlists.importCsv": "Импорт CSV",
  "playlists.importingCsv": "Импорт CSV…",
  "playlists.emptyList": "Плейлистов пока нет. Создайте первый выше.",
  "playlists.trackCount": "Треков: {count}",
  "playlists.rename": "Переименовать",
  "playlists.delete": "Удалить",
  "playlists.renamePrompt": "Новое название плейлиста:",
  "playlists.selectTitle": "Выберите плейлист",
  "playlists.selectDesc":
    "Создайте новый плейлист слева или выберите существующий, чтобы управлять треками и получать рекомендации по нему.",
  "playlists.addTrackPlaceholder": "Выберите трек из библиотеки…",
  "playlists.addTrackBtn": "+ Добавить трек",
  "playlists.emptyTracksTitle": "Плейлист пуст",
  "playlists.emptyTracksDesc":
    "Добавьте треки из библиотеки выше или прямо из вкладки «Библиотека».",
  "playlists.tracksInPlaylist": "Треков в плейлисте: {count}",
  "playlists.recommendFromPlaylist": "Рекомендации по плейлисту",
  "playlists.externalTooltip": "Трек из CSV — используется для рекомендаций",
  "playlists.externalBadgeTitle": "Импортирован из CSV",
  "playlists.removeFromPlaylist": "Убрать из плейлиста",
  "playlists.defaultName": "плейлист",

  "recs.entireLibrary": "Вся библиотека",
  "recs.playlistOption": "Плейлист: {name} ({count})",
  "recs.refresh": "Подобрать рекомендации",
  "recs.refreshing": "Подбор рекомендаций…",
  "recs.exportAi": "Экспорт для ИИ",
  "recs.importJson": "Импорт JSON",
  "recs.emptyTitle": "Рекомендации пока не сформированы",
  "recs.emptyDesc":
    "Выберите источник (вся библиотека или плейлист) и нажмите «Подобрать рекомендации». Подбор работает сразу через открытые ListenBrainz + MusicBrainz API — без ключей и регистрации.",
  "recs.detailAria": "Ссылки на трек",
  "recs.detailLabel": "Перейти к треку",
  "recs.closePanelAria": "Закрыть панель",
  "recs.relevance": "Релевантность: {score}",
  "recs.relevanceTooltip": "Оценка релевантности",
  "recs.externalYandex": "Яндекс Музыка",
  "recs.openMusicBrainz": "Открыть на MusicBrainz ↗",
  "recs.countLabel": "Рекомендовано треков: {count}",
  "recs.clickHint": "Нажмите на трек, чтобы открыть панель перехода",

  "player.nothingPlaying": "Ничего не воспроизводится",
  "player.selectTrack": "Выберите трек из библиотеки",
  "player.prev": "Предыдущий трек",
  "player.play": "Воспроизвести",
  "player.pause": "Пауза",
  "player.next": "Следующий трек",
  "player.shuffle": "Перемешивать",
  "player.repeatOff": "Не повторять",
  "player.repeatAll": "Повторять всё",
  "player.repeatOne": "Повторять один трек",
  "player.muteTooltip": "Выключить звук ({pct}%)",
  "player.unmuteTooltip": "Включить звук",
  "player.volumeTooltip": "Громкость: {pct}%",
  "player.volumeAria": "Выключить или включить звук",

  "ai.exportTitle": "Экспорт промпта для ИИ",
  "ai.sourcePlaylist": "Плейлист «{name}» ({count})",
  "ai.sourceLibrary": "Вся библиотека ({count})",
  "ai.tracksLabel": "Треков:",
  "ai.largeCountWarning":
    "При большом количестве треков расход токенов может быть ощутимым (особенно на платных моделях), а ответ — оборваться.",
  "ai.generatingPrompt": "Формирование промпта…",
  "ai.saveMd": "Сохранить в .md",
  "ai.copyPrompt": "Скопировать промпт",
  "ai.importTitle": "Импорт JSON от ИИ",
  "ai.importAria": "Импорт JSON-рекомендаций от ИИ",
  "ai.importHint":
    "Вставьте ответ от ChatGPT, Claude, Gemini, DeepSeek или локальной LLM — поддерживаются чистый JSON, блок ```json``` и обычный массив.",
  "ai.importPlaceholder":
    '{ "recommendations": [ { "artist": "...", "title": "...", "score": 9.2, "reason": "..." } ] }',
  "ai.enrichCovers": "Подгрузить обложки из MusicBrainz в фоне",
  "ai.loadFile": "Загрузить из файла",
  "ai.importBtn": "Импортировать",
  "ai.importingBtn": "Импорт…",

  "dialog.pickFolder": "Выберите папку с музыкой",
  "dialog.pickCsv": "Выберите CSV-файл с треками",
  "dialog.csvFilter": "CSV таблицы",
  "dialog.savePrompt": "Сохранить промпт для ИИ",
  "dialog.mdFilter": "Markdown",
  "dialog.txtFilter": "Текст",
  "dialog.pickAiJson": "Выберите файл с ответом ИИ",
  "dialog.jsonFilter": "JSON / Текст",

  "notice.seekError": "Ошибка перемотки: {err}",
  "notice.volumeError": "Ошибка громкости: {err}",
  "notice.openUrlError": "Не удалось открыть ссылку: {err}",
  "notice.playError": "Ошибка воспроизведения: {err}",
  "notice.switchError": "Ошибка переключения трека: {err}",
  "notice.scanningFolder": "Сканирование папки: {path}…",
  "notice.scanDone":
    "Сканирование завершено (файлов: {files}): добавлено {added}, обновлено {updated}{skipped}",
  "notice.scanSkipped": ", пропущено: {count}",
  "notice.scanError": "Ошибка сканирования: {err}",
  "notice.removeTrackError": "Не удалось удалить трек: {err}",
  "notice.loadPlaylistError": "Ошибка загрузки плейлиста: {err}",
  "notice.importingCsv": "Импорт CSV-таблицы…",
  "notice.csvDone":
    "Импортирован плейлист «{name}»: {count} треков{skipped}. Нажмите «Рекомендации по плейлисту».",
  "notice.csvError": "Ошибка импорта CSV: {err}",
  "notice.playlistCreated": "Плейлист «{name}» создан",
  "notice.createPlaylistError": "Ошибка создания плейлиста: {err}",
  "notice.renamePlaylistError": "Ошибка переименования: {err}",
  "notice.deletePlaylistError": "Ошибка удаления плейлиста: {err}",
  "notice.trackAdded": "Трек добавлен в «{name}»",
  "notice.trackAlreadyInPlaylist": "Трек уже есть в «{name}»",
  "notice.addTrackError": "Ошибка добавления трека: {err}",
  "notice.removeFromPlaylistError": "Ошибка удаления из плейлиста: {err}",
  "notice.resolvingTags": "Распознавание исполнителей и названий через MusicBrainz…",
  "notice.resolvedCount": "Распознано треков: {count}",
  "notice.resolvedNone": "Новых совпадений в MusicBrainz не найдено",
  "notice.resolveError": "Ошибка распознавания: {err}",
  "notice.recsDone": "Подобрано рекомендаций: {count}",
  "notice.recsError": "Ошибка получения рекомендаций: {err}",
  "notice.autoAdded": "Автоматически добавлены новые треки: +{count}",
  "notice.initError": "Ошибка загрузки данных: {err}",
  "notice.promptError": "Не удалось сформировать промпт: {err}",
  "notice.promptCopied": "Промпт скопирован в буфер обмена",
  "notice.promptCopyError": "Не удалось скопировать промпт: {err}",
  "notice.promptSaved": "Промпт сохранён в файл",
  "notice.promptSaveError": "Не удалось сохранить промпт: {err}",
  "notice.aiImported": "Импортировано рекомендаций от ИИ: {count}",
  "notice.aiEmptyInput": "Вставьте JSON-ответ от ИИ или выберите файл.",

  "lyrics.toggleTooltip": "Текст песни",
  "lyrics.panelTitle": "Текст песни",
  "lyrics.panelAria": "Текст песни",
  "lyrics.noTrackTitle": "Ничего не воспроизводится",
  "lyrics.noTrackDesc": "Включите трек из библиотеки, чтобы увидеть текст.",
  "lyrics.loading": "Поиск текста…",
  "lyrics.notFoundTitle": "Текст не найден",
  "lyrics.notFoundDesc":
    "Не удалось найти текст на LRCLIB или рядом с аудиофайлом.",
  "lyrics.instrumentalTitle": "Инструментальная композиция",
  "lyrics.instrumentalDesc": "Для этого трека указано отсутствие вокала.",
  "lyrics.pickLrcBtn": "Выбрать .lrc файл",
  "lyrics.retryBtn": "Повторить поиск",
  "lyrics.importTooltip": "Импортировать .lrc файл",
  "lyrics.retryTooltip": "Повторить поиск текста",
  "lyrics.sourceLocal": "Локальный .lrc",
  "lyrics.sourceImported": "Импорт .lrc",
  "lyrics.sourceLrclib": "LRCLIB",
  "lyrics.seekHint": "Кликните по строке для перемотки",
  "dialog.pickLrc": "Выберите файл текста (.lrc)",
  "dialog.lrcFilter": "Файлы текстов (.lrc, .txt)",
  "notice.lrcImported": "Текст песни загружен из .lrc файла",
  "notice.lrcError": "Ошибка загрузки .lrc: {err}",
  "notice.lyricsError": "Ошибка загрузки текста: {err}",

  "eq.toggleTooltip": "Эквалайзер",
  "eq.title": "Эквалайзер",
  "eq.ariaLabel": "Эквалайзер",
  "eq.on": "Вкл",
  "eq.off": "Выкл",
  "eq.modeSimple": "Простой",
  "eq.modeParametric": "Параметрический",
  "eq.presetFlat": "Flat",
  "eq.presetRock": "Rock",
  "eq.presetElectronic": "Electronic / Synthpop",
  "eq.presetBassBoost": "Bass Boost",
  "eq.presetVocal": "Vocal",
  "eq.presetCustom": "Пользовательский",
  "eq.preamp": "Preamp",
  "eq.autoPreamp": "Auto-Preamp",
  "eq.autoPreampTooltip": "Автоматически снижать усиление, чтобы избежать клиппинга выше 0 dB",
  "eq.reset": "Сброс",
  "eq.colType": "Тип",
  "eq.colFreq": "Hz",
  "eq.colGain": "dB",
  "eq.colQ": "Q",
  "eq.typeLowShelf": "Low Shelf",
  "eq.typePeaking": "Peaking",
  "eq.typeHighShelf": "High Shelf",
  "eq.addBand": "+ Добавить полосу",
  "eq.removeBand": "Удалить полосу",
  "eq.maxBandsHint": "Максимум 16 полос",
  "eq.enabledTooltip":
    "Включить или выключить обработку звука (в выключенном состоянии 0% нагрузки на ЦП)",
  "eq.modeSimpleTooltip":
    "10 фиксированных частот от глубокого баса (31 Гц) до высоких (16 кГц)",
  "eq.modeParametricTooltip":
    "Точная настройка частоты, ширины (Q) и типа фильтра (до 16 полос)",
  "eq.presetTooltip": "Готовый профиль звучания",
  "eq.preampTooltip": "Общее усиление или ослабление громкости до эквалайзера",
  "eq.resetTooltip": "Сбросить все полосы в 0 dB (Flat)",
  "eq.colTypeTooltip":
    "Low Shelf — все низы; Peaking — одна частота; High Shelf — все верха",
  "eq.colFreqTooltip":
    "Центральная частота (20–20000 Гц): бас < 250, середина 250–4000, верха > 4000",
  "eq.colGainTooltip": "Усиление (+) или ослабление (−) выбранной частоты",
  "eq.colQTooltip":
    "Ширина полосы: меньше Q — шире охват, больше Q — точнее и уже",
  "eq.hintSimple":
    "31–250 Гц: бас · 500–2k: вокал и середина · 4k–16k: чёткость и верха · Auto-Preamp защищает от перегруза",
  "eq.hintParametric":
    "Low/High Shelf — плавный сдвиг низов/верхов · Peaking — точечная полоса · Q — ширина (больше Q = уже)",
  "notice.eqError": "Ошибка эквалайзера: {err}",
} as const;

export type TranslationKey = keyof typeof RU;

const EN: Record<TranslationKey, string> = {
  "common.unknownArtist": "Unknown artist",
  "common.close": "Close",
  "common.closeEsc": "Close (Esc)",

  "tabs.ariaLabel": "Sections",
  "tabs.library": "Library",
  "tabs.playlists": "Playlists",
  "tabs.recommendations": "Recommendations",
  "lang.toggleTooltip": "Switch interface language (RU / EN)",

  "col.title": "Title",
  "col.artist": "Artist",
  "col.album": "Album",
  "col.duration": "Time",
  "col.statsTooltip": "Plays / Skips",
  "col.reason": "Why recommended",
  "col.score": "Score",

  "library.searchPlaceholder": "Search by title, artist, album…",
  "library.resolveTags": "Identify tags ({count})",
  "library.resolving": "Identifying…",
  "library.addFolder": "+ Add folder",
  "library.scanning": "Scanning…",
  "library.emptyTitle": "Library is empty",
  "library.emptyDesc":
    "Add a folder with local audio files (MP3, FLAC, OGG, WAV) to read tags, extract covers, and start listening.",
  "library.noMatchTitle": "No matches found",
  "library.noMatchDesc": 'No tracks match "{query}".',
  "library.showing": "Showing {shown} of {total}",
  "library.noPlaylistsYet": "Create a playlist first",
  "library.addToPlaylist": "Add to playlist",
  "library.removeTrack": "Remove from library",

  "playlists.newPlaceholder": "New playlist…",
  "playlists.create": "Create",
  "playlists.importCsv": "Import CSV",
  "playlists.importingCsv": "Importing CSV…",
  "playlists.emptyList": "No playlists yet. Create your first one above.",
  "playlists.trackCount": "Tracks: {count}",
  "playlists.rename": "Rename",
  "playlists.delete": "Delete",
  "playlists.renamePrompt": "New playlist name:",
  "playlists.selectTitle": "Select a playlist",
  "playlists.selectDesc":
    "Create a new playlist on the left or select an existing one to manage tracks and get recommendations from it.",
  "playlists.addTrackPlaceholder": "Choose a track from library…",
  "playlists.addTrackBtn": "+ Add track",
  "playlists.emptyTracksTitle": "Playlist is empty",
  "playlists.emptyTracksDesc":
    "Add tracks from the library above or directly from the Library tab.",
  "playlists.tracksInPlaylist": "Tracks in playlist: {count}",
  "playlists.recommendFromPlaylist": "Recommend from playlist",
  "playlists.externalTooltip": "Track from CSV — used for recommendations",
  "playlists.externalBadgeTitle": "Imported from CSV",
  "playlists.removeFromPlaylist": "Remove from playlist",
  "playlists.defaultName": "playlist",

  "recs.entireLibrary": "Entire library",
  "recs.playlistOption": "Playlist: {name} ({count})",
  "recs.refresh": "Get recommendations",
  "recs.refreshing": "Finding tracks…",
  "recs.exportAi": "Export for AI",
  "recs.importJson": "Import JSON",
  "recs.emptyTitle": "No recommendations yet",
  "recs.emptyDesc":
    'Choose a source (entire library or a playlist) and click "Get recommendations". Powered by free ListenBrainz + MusicBrainz APIs — no keys or sign-up required.',
  "recs.detailAria": "Track links",
  "recs.detailLabel": "Open track on",
  "recs.closePanelAria": "Close panel",
  "recs.relevance": "Relevance: {score}",
  "recs.relevanceTooltip": "Relevance score",
  "recs.externalYandex": "Yandex Music",
  "recs.openMusicBrainz": "Open on MusicBrainz ↗",
  "recs.countLabel": "Recommended tracks: {count}",
  "recs.clickHint": "Click a track to open the links panel",

  "player.nothingPlaying": "Nothing playing",
  "player.selectTrack": "Select a track from your library",
  "player.prev": "Previous track",
  "player.play": "Play",
  "player.pause": "Pause",
  "player.next": "Next track",
  "player.shuffle": "Shuffle",
  "player.repeatOff": "Repeat off",
  "player.repeatAll": "Repeat all",
  "player.repeatOne": "Repeat one",
  "player.muteTooltip": "Mute ({pct}%)",
  "player.unmuteTooltip": "Unmute",
  "player.volumeTooltip": "Volume: {pct}%",
  "player.volumeAria": "Toggle mute",

  "ai.exportTitle": "Export prompt for AI",
  "ai.sourcePlaylist": 'Playlist "{name}" ({count})',
  "ai.sourceLibrary": "Entire library ({count})",
  "ai.tracksLabel": "Tracks:",
  "ai.largeCountWarning":
    "Large track counts can consume a noticeable number of tokens (especially on paid models) and the response may get cut off.",
  "ai.generatingPrompt": "Generating prompt…",
  "ai.saveMd": "Save as .md",
  "ai.copyPrompt": "Copy prompt",
  "ai.importTitle": "Import JSON from AI",
  "ai.importAria": "Import AI JSON recommendations",
  "ai.importHint":
    "Paste a response from ChatGPT, Claude, Gemini, DeepSeek, or a local LLM — raw JSON, ```json``` code blocks, and plain arrays are all supported.",
  "ai.importPlaceholder":
    '{ "recommendations": [ { "artist": "...", "title": "...", "score": 9.2, "reason": "..." } ] }',
  "ai.enrichCovers": "Fetch covers from MusicBrainz in background",
  "ai.loadFile": "Load from file",
  "ai.importBtn": "Import",
  "ai.importingBtn": "Importing…",

  "dialog.pickFolder": "Choose a music folder",
  "dialog.pickCsv": "Choose a CSV file with tracks",
  "dialog.csvFilter": "CSV spreadsheets",
  "dialog.savePrompt": "Save AI prompt",
  "dialog.mdFilter": "Markdown",
  "dialog.txtFilter": "Text",
  "dialog.pickAiJson": "Choose AI response file",
  "dialog.jsonFilter": "JSON / Text",

  "notice.seekError": "Seek error: {err}",
  "notice.volumeError": "Volume error: {err}",
  "notice.openUrlError": "Failed to open link: {err}",
  "notice.playError": "Playback error: {err}",
  "notice.switchError": "Failed to switch track: {err}",
  "notice.scanningFolder": "Scanning folder: {path}…",
  "notice.scanDone":
    "Scan complete ({files} files): added {added}, updated {updated}{skipped}",
  "notice.scanSkipped": ", skipped: {count}",
  "notice.scanError": "Scan error: {err}",
  "notice.removeTrackError": "Failed to remove track: {err}",
  "notice.loadPlaylistError": "Failed to load playlist: {err}",
  "notice.importingCsv": "Importing CSV spreadsheet…",
  "notice.csvDone":
    'Imported playlist "{name}": {count} tracks{skipped}. Click "Recommend from playlist".',
  "notice.csvError": "CSV import error: {err}",
  "notice.playlistCreated": 'Playlist "{name}" created',
  "notice.createPlaylistError": "Failed to create playlist: {err}",
  "notice.renamePlaylistError": "Failed to rename playlist: {err}",
  "notice.deletePlaylistError": "Failed to delete playlist: {err}",
  "notice.trackAdded": 'Added track to "{name}"',
  "notice.trackAlreadyInPlaylist": 'Track is already in "{name}"',
  "notice.addTrackError": "Failed to add track: {err}",
  "notice.removeFromPlaylistError": "Failed to remove from playlist: {err}",
  "notice.resolvingTags": "Identifying artists and titles via MusicBrainz…",
  "notice.resolvedCount": "Tracks identified: {count}",
  "notice.resolvedNone": "No new matches found on MusicBrainz",
  "notice.resolveError": "Tag lookup error: {err}",
  "notice.recsDone": "Recommendations ready: {count}",
  "notice.recsError": "Failed to get recommendations: {err}",
  "notice.autoAdded": "Automatically added new tracks: +{count}",
  "notice.initError": "Failed to load data: {err}",
  "notice.promptError": "Failed to build prompt: {err}",
  "notice.promptCopied": "Prompt copied to clipboard",
  "notice.promptCopyError": "Failed to copy prompt: {err}",
  "notice.promptSaved": "Prompt saved to file",
  "notice.promptSaveError": "Failed to save prompt: {err}",
  "notice.aiImported": "Imported AI recommendations: {count}",
  "notice.aiEmptyInput": "Paste a JSON response from an AI or choose a file.",

  "lyrics.toggleTooltip": "Lyrics",
  "lyrics.panelTitle": "Lyrics",
  "lyrics.panelAria": "Song lyrics",
  "lyrics.noTrackTitle": "Nothing playing",
  "lyrics.noTrackDesc": "Play a track from your library to view its lyrics.",
  "lyrics.loading": "Searching for lyrics…",
  "lyrics.notFoundTitle": "Lyrics not found",
  "lyrics.notFoundDesc":
    "Could not find lyrics on LRCLIB or next to the audio file.",
  "lyrics.instrumentalTitle": "Instrumental track",
  "lyrics.instrumentalDesc": "This track is marked as instrumental.",
  "lyrics.pickLrcBtn": "Choose .lrc file",
  "lyrics.retryBtn": "Retry search",
  "lyrics.importTooltip": "Import .lrc file",
  "lyrics.retryTooltip": "Retry lyrics search",
  "lyrics.sourceLocal": "Local .lrc",
  "lyrics.sourceImported": "Imported .lrc",
  "lyrics.sourceLrclib": "LRCLIB",
  "lyrics.seekHint": "Click any line to seek",
  "dialog.pickLrc": "Choose a lyrics file (.lrc)",
  "dialog.lrcFilter": "Lyrics files (.lrc, .txt)",
  "notice.lrcImported": "Lyrics loaded from .lrc file",
  "notice.lrcError": "Failed to load .lrc: {err}",
  "notice.lyricsError": "Failed to load lyrics: {err}",

  "eq.toggleTooltip": "Equalizer",
  "eq.title": "Equalizer",
  "eq.ariaLabel": "Equalizer",
  "eq.on": "On",
  "eq.off": "Off",
  "eq.modeSimple": "Simple",
  "eq.modeParametric": "Parametric",
  "eq.presetFlat": "Flat",
  "eq.presetRock": "Rock",
  "eq.presetElectronic": "Electronic / Synthpop",
  "eq.presetBassBoost": "Bass Boost",
  "eq.presetVocal": "Vocal",
  "eq.presetCustom": "Custom",
  "eq.preamp": "Preamp",
  "eq.autoPreamp": "Auto-Preamp",
  "eq.autoPreampTooltip": "Automatically lower preamp to prevent clipping above 0 dB",
  "eq.reset": "Reset",
  "eq.colType": "Type",
  "eq.colFreq": "Hz",
  "eq.colGain": "dB",
  "eq.colQ": "Q",
  "eq.typeLowShelf": "Low Shelf",
  "eq.typePeaking": "Peaking",
  "eq.typeHighShelf": "High Shelf",
  "eq.addBand": "+ Add band",
  "eq.removeBand": "Remove band",
  "eq.maxBandsHint": "Maximum 16 bands",
  "eq.enabledTooltip":
    "Enable or bypass audio processing (0% CPU when off)",
  "eq.modeSimpleTooltip":
    "10 fixed frequencies from deep bass (31 Hz) to treble (16 kHz)",
  "eq.modeParametricTooltip":
    "Fine control over frequency, bandwidth (Q), and filter type (up to 16 bands)",
  "eq.presetTooltip": "Sound profile preset",
  "eq.preampTooltip": "Overall gain before equalization",
  "eq.resetTooltip": "Reset all bands to 0 dB (Flat)",
  "eq.colTypeTooltip":
    "Low Shelf — all lows; Peaking — single band; High Shelf — all highs",
  "eq.colFreqTooltip":
    "Center frequency (20–20000 Hz): bass < 250, mids 250–4000, treble > 4000",
  "eq.colGainTooltip": "Boost (+) or cut (−) at the selected frequency",
  "eq.colQTooltip":
    "Bandwidth: lower Q = wider curve, higher Q = narrower peak",
  "eq.hintSimple":
    "31–250 Hz: bass · 500–2k: vocals & mids · 4k–16k: clarity & treble · Auto-Preamp prevents clipping",
  "eq.hintParametric":
    "Low/High Shelf — smooth bass/treble tilt · Peaking — targeted band · Q — width (higher Q = narrower)",
  "notice.eqError": "Equalizer error: {err}",
};

const DICTIONARIES: Record<Lang, Record<TranslationKey, string>> = {
  ru: RU,
  en: EN,
};

function detectInitialLang(): Lang {
  try {
    const saved = window.localStorage.getItem(STORAGE_KEY);
    if (saved === "ru" || saved === "en") {
      return saved;
    }
  } catch {
    // Ignore storage access issues
  }
  const nav = (window.navigator?.language ?? "").toLowerCase();
  return nav.startsWith("ru") ? "ru" : "en";
}

let currentLang: Lang = detectInitialLang();
if (typeof document !== "undefined") {
  document.documentElement.lang = currentLang;
}

export function getLang(): Lang {
  return currentLang;
}

export function setLang(lang: Lang): void {
  currentLang = lang;
  try {
    window.localStorage.setItem(STORAGE_KEY, lang);
  } catch {
    // Ignore storage access issues
  }
  if (typeof document !== "undefined") {
    document.documentElement.lang = lang;
  }
}

export function toggleLang(): Lang {
  const next: Lang = currentLang === "ru" ? "en" : "ru";
  setLang(next);
  return next;
}

export function t(
  key: TranslationKey,
  params?: Record<string, string | number>,
): string {
  const template = DICTIONARIES[currentLang][key] ?? RU[key] ?? key;
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (match, name: string) =>
    Object.prototype.hasOwnProperty.call(params, name)
      ? String(params[name])
      : match,
  );
}

export function formatArtistDisplay(artist: string): string {
  const trimmed = artist.trim();
  if (!trimmed || trimmed === RU["common.unknownArtist"]) {
    return t("common.unknownArtist");
  }
  return artist;
}
