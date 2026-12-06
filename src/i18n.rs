//! UI strings in English and Korean. Every user-visible string lives here so
//! both backends (tray menu, panel, toasts) stay in sync across
//! languages. The language is persisted in [`crate::state::Persist::lang`];
//! the first run picks a default from the OS locale (`state::detect_lang`).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    En,
    Ko,
}

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ko => "ko",
        }
    }

    /// The uppercase abbreviation shown on the panel's language-switch button
    /// (distinct from [`Lang::code`], which is the lowercase persisted form).
    pub fn short_label(self) -> &'static str {
        match self {
            Lang::En => "EN",
            Lang::Ko => "KO",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        match code {
            "en" => Some(Lang::En),
            "ko" => Some(Lang::Ko),
            _ => None,
        }
    }

    pub fn toggled(self) -> Lang {
        match self {
            Lang::En => Lang::Ko,
            Lang::Ko => Lang::En,
        }
    }
}

#[derive(Clone, Copy)]
pub enum AccessibilityText {
    Copy, PetCat, ScrollHistory, ScrollQueue, KeyboardMode, More, PasteText, Delete, Tags, Search, SourceAll, ListView, CardView,
    QueuePending, QueueDone, ChangeShortcut, Companion, Undo,
}
pub fn accessibility(lang: Lang, text: AccessibilityText) -> &'static str {
    use AccessibilityText::*;
    let (en, ko) = match text {
        Copy => ("Copy clip", "클립 복사"),
        PetCat => ("Pet the cat", "고양이 쓰다듬기"),
        ScrollHistory => ("Scroll clipboard history", "클립보드 기록 스크롤"),
        ScrollQueue => ("Scroll queue", "대기열 스크롤"),
        KeyboardMode => ("Ctrl+F6 controls · Tab/Shift+Tab moves focus · Enter activates · Esc exits", "Ctrl+F6 컨트롤 탐색 · Tab/Shift+Tab 초점 이동 · Enter 실행 · Esc 종료"),
        More => ("More actions", "추가 동작"),
        PasteText => ("Paste as plain text", "일반 텍스트로 붙여넣기"),
        Delete => ("Delete clip", "클립 삭제"),
        Tags => ("Edit tags", "태그 편집"),
        Search => ("Search clipboard history", "클립보드 기록 검색"),
        SourceAll => ("All sources", "모든 앱"),
        ListView => ("List view", "목록 보기"),
        CardView => ("Card view", "카드 보기"),
        QueuePending => ("Pending", "대기 중"),
        QueueDone => ("Completed", "완료"),
        ChangeShortcut => ("Change shortcut", "단축키 변경"),
        Companion => ("ClipCat companion", "ClipCat 고양이 동반자"),
        Undo => ("Undo deletion", "삭제 취소"),
    };
    match lang { Lang::En => en, Lang::Ko => ko }
}

/// Every fixed UI string. Formatted strings get helper fns below.
#[derive(Clone, Copy)]
pub enum Msg {
    // tray menu (native backend)
    MenuCapturePause,
    MenuSize,
    SizeSmall,
    SizeNormal,
    SizeLarge,
    MenuAccessory,
    AccNone,
    AccRedScarf,
    AccGlasses,
    AccBlueBeanie,
    AccHeadphones,
    AccGoldCrown,
    AccWizardHat,
    AccSprout,
    AccLuckyClover,
    AccPudding,
    MenuSound,
    SoundOff,
    SoundEvents,
    SoundAll,
    MenuWindowLevel,
    WinLevelTop,
    WinLevelNormal,
    WinLevelHide,
    MenuLock,
    MenuLanguage,
    MenuAutostart,
    MenuLoginStart,
    Cancel,
    MenuAbout,
    MenuGithub,
    MenuExit,
    // clipboard panel
    PanelTitle,
    SearchHint,
    TagEditHint,
    TagEditKeys,
    TipTags,
    ImageClip,
    ToastTagsSaved,
    ToastTagsInvalid,
    PanelEmpty,
    PanelNoMatch,
    CompanionChoose,
    CompanionClipboard,
    CompanionGuide,
    EmptyHelp,
    NoMatchHelp,
    PausedEmpty,
    PausedHelp,
    FooterKeys,
    MenuAutoClose,
    MenuPasteOnSelect,
    ToastCopied,
    OutputPreparing,
    OutputCancelled,
    OutputFailed,
    ToastPasteOn,
    ToastPasteOff,
    ToastDeleted,
    ToastRestored,
    ToastClearConfirm,
    ToastCapturePaused,
    ToastCaptureOn,
    ToastAutoCloseOn,
    ToastAutoCloseOff,
    /// Toast shown by the per-row "paste as text" action (ADR-0014).
    PastePermissionTitle,
    PastePermissionBody,
    ToastPastedPlain,
    // panel header-icon tooltips
    TipView,
    TipFilter,
    TipPause,
    TipResume,
    TipClear,
    TipLang,
    TipClose,
    TipPin,
    TipUnpin,
    // auto-update (ADR-0009)
    MenuAutoUpdate,
    ToastUpdateDownloading,
    ToastUpdateFailed,
    // OS hotkey registration failure
    ToastHotkeyFailed,
}

/// Looks up a fixed string for the language.
pub fn t(lang: Lang, msg: Msg) -> &'static str {
    use Msg::*;
    match (msg, lang) {
        (MenuCapturePause, Lang::En) => "Pause clip capture",
        (MenuCapturePause, Lang::Ko) => "클립 수집 일시정지",
        (MenuSize, Lang::En) => "Size",
        (MenuSize, Lang::Ko) => "크기",
        (SizeSmall, Lang::En) => "Small",
        (SizeSmall, Lang::Ko) => "작게",
        (SizeNormal, Lang::En) => "Normal",
        (SizeNormal, Lang::Ko) => "보통",
        (SizeLarge, Lang::En) => "Large",
        (SizeLarge, Lang::Ko) => "크게",
        (MenuAccessory, Lang::En) => "Accessory",
        (MenuAccessory, Lang::Ko) => "액세서리",
        (AccNone, Lang::En) => "None",
        (AccNone, Lang::Ko) => "없음",
        (AccRedScarf, Lang::En) => "RED SCARF",
        (AccRedScarf, Lang::Ko) => "빨간 목도리",
        (AccGlasses, Lang::En) => "GLASSES",
        (AccGlasses, Lang::Ko) => "동그란 안경",
        (AccBlueBeanie, Lang::En) => "BLUE BEANIE",
        (AccBlueBeanie, Lang::Ko) => "파란 비니",
        (AccHeadphones, Lang::En) => "HEADPHONES",
        (AccHeadphones, Lang::Ko) => "헤드폰",
        (AccGoldCrown, Lang::En) => "GOLD CROWN",
        (AccGoldCrown, Lang::Ko) => "황금 왕관",
        (AccWizardHat, Lang::En) => "WIZARD HAT",
        (AccWizardHat, Lang::Ko) => "마법사 모자",
        (AccSprout, Lang::En) => "SPROUT",
        (AccSprout, Lang::Ko) => "새싹",
        (AccLuckyClover, Lang::En) => "LUCKY CLOVER",
        (AccLuckyClover, Lang::Ko) => "네잎클로버",
        (AccPudding, Lang::En) => "PUDDING",
        (AccPudding, Lang::Ko) => "푸딩",
        (MenuSound, Lang::En) => "Sound",
        (MenuSound, Lang::Ko) => "소리",
        (SoundOff, Lang::En) => "Off",
        (SoundOff, Lang::Ko) => "끄기",
        (SoundEvents, Lang::En) => "Events only",
        (SoundEvents, Lang::Ko) => "이벤트 소리만",
        (SoundAll, Lang::En) => "Events",
        (SoundAll, Lang::Ko) => "이벤트 소리",
        (MenuWindowLevel, Lang::En) => "Window",
        (MenuWindowLevel, Lang::Ko) => "창",
        (WinLevelTop, Lang::En) => "Always on top",
        (WinLevelTop, Lang::Ko) => "항상 위",
        (WinLevelNormal, Lang::En) => "Normal",
        (WinLevelNormal, Lang::Ko) => "보통",
        (WinLevelHide, Lang::En) => "Hide",
        (WinLevelHide, Lang::Ko) => "숨기기",
        (MenuLock, Lang::En) => "Lock position",
        (MenuLock, Lang::Ko) => "위치 잠금",
        (MenuLanguage, _) => "Language (언어)",
        (MenuAutostart, Lang::En) => "Run at Windows startup",
        (MenuAutostart, Lang::Ko) => "Windows 시작 시 자동 실행",
        (MenuLoginStart, Lang::En) => "Run at login",
        (MenuLoginStart, Lang::Ko) => "로그인 시 자동 실행",
        (Cancel, Lang::En) => "Cancel",
        (Cancel, Lang::Ko) => "취소",
        (MenuAbout, Lang::En) => "About ClipCat",
        (MenuAbout, Lang::Ko) => "ClipCat 정보",
        (MenuGithub, _) => "GitHub",
        (MenuExit, Lang::En) => "Quit",
        (MenuExit, Lang::Ko) => "종료",
        (PanelTitle, Lang::En) => "CLIPBOARD",
        (PanelTitle, Lang::Ko) => "클립보드",
        (SearchHint, Lang::En) => "Search text or #tag...",
        (SearchHint, Lang::Ko) => "내용 또는 #태그 검색...",
        (TagEditHint, Lang::En) => "Tags: work, reference",
        (TagEditHint, Lang::Ko) => "태그: 업무, 참고",
        (TagEditKeys, Lang::En) => "COMMA / SPACE SEPARATES | ENTER SAVE | ESC CANCEL",
        (TagEditKeys, Lang::Ko) => "쉼표·공백으로 구분 | Enter 저장 | Esc 취소",
        (TipTags, Lang::En) => "Edit tags (Ctrl/Cmd+T)",
        (TipTags, Lang::Ko) => "태그 편집 (Ctrl/Cmd+T)",
        (ImageClip, Lang::En) => "Image",
        (ImageClip, Lang::Ko) => "이미지",
        (ToastTagsSaved, Lang::En) => "Tags saved",
        (ToastTagsSaved, Lang::Ko) => "태그 저장됨",
        (ToastTagsInvalid, Lang::En) => "Use up to 8 tags, 24 characters each",
        (ToastTagsInvalid, Lang::Ko) => "태그는 최대 8개, 각각 24자까지 입력하세요",
        (PanelEmpty, Lang::En) => "Copy something - it lands here!",
        (PanelEmpty, Lang::Ko) => "복사하면 여기에 쌓여요!",
        (PanelNoMatch, Lang::En) => "No matching clips",
        (PanelNoMatch, Lang::Ko) => "검색 결과가 없어요",
        (CompanionChoose, Lang::En) => "Choose cat",
        (CompanionChoose, Lang::Ko) => "고양이 선택",
        (CompanionClipboard, Lang::En) => "Clipboard",
        (CompanionClipboard, Lang::Ko) => "클립보드",
        (CompanionGuide, Lang::En) => "Click to pet · Drag to move",
        (CompanionGuide, Lang::Ko) => "클릭으로 교감 · 드래그로 이동",
        (EmptyHelp, Lang::En) => "Copy text in another app to start.",
        (EmptyHelp, Lang::Ko) => "다른 앱에서 텍스트를 복사해 보세요.",
        (NoMatchHelp, Lang::En) => "Esc clears search and app filters.",
        (NoMatchHelp, Lang::Ko) => "Esc로 검색과 앱 필터를 해제하세요.",
        (PausedEmpty, Lang::En) => "Clipboard capture is paused",
        (PausedEmpty, Lang::Ko) => "클립 수집을 잠시 멈췄어요",
        (PausedHelp, Lang::En) => "Use Resume above to collect new clips.",
        (PausedHelp, Lang::Ko) => "상단 재개 버튼으로 수집을 시작하세요.",
        (FooterKeys, Lang::En) => "^F6 CONTROLS | ^T TAGS | ENTER COPY | ^ENTER TEXT | ^0-9 QUICK | DEL DELETE | ^Z UNDO | ^P PIN | TAB APP",
        (FooterKeys, Lang::Ko) => "^F6 컨트롤 탐색 | ^T 태그 | Enter 복사 | ^Enter 텍스트 | ^0-9 바로 복사 | Del 삭제 | ^Z 복구 | ^P 고정 | Tab 앱별",
        (MenuAutoClose, Lang::En) => "Close panel after copy",
        (MenuAutoClose, Lang::Ko) => "복사 후 패널 자동 닫기",
        (MenuPasteOnSelect, Lang::En) => "Embedded panel: paste on select",
        (MenuPasteOnSelect, Lang::Ko) => "내장 패널: 선택 시 바로 붙여넣기",
        (ToastCopied, Lang::En) => "COPIED!",
        (ToastCopied, Lang::Ko) => "복사됨!",
        (OutputPreparing, Lang::En) => "Preparing image…",
        (OutputPreparing, Lang::Ko) => "이미지 준비 중…",
        (OutputCancelled, Lang::En) => "Image output cancelled: clipboard or destination changed",
        (OutputCancelled, Lang::Ko) => "클립보드 또는 대상이 바뀌어 이미지 출력을 취소했어요",
        (OutputFailed, Lang::En) => "Could not prepare image. Try again.",
        (OutputFailed, Lang::Ko) => "이미지를 준비하지 못했어요. 다시 시도해 주세요",
        (ToastPasteOn, Lang::En) => "EMBEDDED AUTO-PASTE ON",
        (ToastPasteOn, Lang::Ko) => "내장 패널 자동 붙여넣기 켜짐",
        (ToastPasteOff, Lang::En) => "EMBEDDED AUTO-PASTE OFF",
        (ToastPasteOff, Lang::Ko) => "내장 패널 자동 붙여넣기 꺼짐",
        (ToastDeleted, Lang::En) => "DELETED - CTRL+Z TO UNDO",
        (ToastDeleted, Lang::Ko) => "삭제됨 - Ctrl+Z로 복구",
        (ToastRestored, Lang::En) => "RESTORED!",
        (ToastRestored, Lang::Ko) => "복구됨!",
        (ToastClearConfirm, Lang::En) => "PRESS AGAIN TO CLEAR ALL",
        (ToastClearConfirm, Lang::Ko) => "한 번 더 누르면 모두 삭제돼요",
        (ToastCapturePaused, Lang::En) => "CAPTURE PAUSED",
        (ToastCapturePaused, Lang::Ko) => "클립 수집 일시정지",
        (ToastCaptureOn, Lang::En) => "CAPTURE ON",
        (ToastCaptureOn, Lang::Ko) => "클립 수집 재개",
        (ToastAutoCloseOn, Lang::En) => "PANEL CLOSES AFTER COPY",
        (ToastAutoCloseOn, Lang::Ko) => "복사 후 패널을 닫아요",
        (ToastAutoCloseOff, Lang::En) => "PANEL STAYS OPEN AFTER COPY",
        (ToastAutoCloseOff, Lang::Ko) => "복사 후에도 패널이 열려 있어요",
        (PastePermissionTitle, Lang::En) => "Allow ClipCat to paste",
        (PastePermissionTitle, Lang::Ko) => "ClipCat 붙여넣기 권한",
        (PastePermissionBody, Lang::En) => "The selection was copied. To paste automatically, allow ClipCat in System Settings > Privacy & Security > Accessibility. You can also paste manually with Command+V.",
        (PastePermissionBody, Lang::Ko) => "선택 항목을 복사했어요. 자동으로 붙여넣으려면 시스템 설정 > 개인정보 보호 및 보안 > 손쉬운 사용에서 ClipCat을 허용하세요. Command+V로 직접 붙여넣을 수도 있어요.",
        (ToastPastedPlain, Lang::En) => "PASTED AS TEXT",
        (ToastPastedPlain, Lang::Ko) => "텍스트로 붙여넣었어요",
        (TipView, Lang::En) => "List / card view",
        (TipView, Lang::Ko) => "목록 / 카드 보기",
        (TipFilter, Lang::En) => "Filter by app",
        (TipFilter, Lang::Ko) => "앱별 필터",
        (TipPause, Lang::En) => "Pause capture",
        (TipPause, Lang::Ko) => "수집 일시정지",
        (TipResume, Lang::En) => "Resume capture",
        (TipResume, Lang::Ko) => "수집 다시 시작",
        (TipClear, Lang::En) => "Clear history",
        (TipClear, Lang::Ko) => "기록 비우기",
        (TipLang, Lang::En) => "Language",
        (TipLang, Lang::Ko) => "언어",
        (TipClose, Lang::En) => "Close",
        (TipClose, Lang::Ko) => "닫기",
        (TipPin, Lang::En) => "Pin (Ctrl/Cmd+P)",
        (TipPin, Lang::Ko) => "고정 (Ctrl/Cmd+P)",
        (TipUnpin, Lang::En) => "Unpin (Ctrl/Cmd+P)",
        (TipUnpin, Lang::Ko) => "고정 해제 (Ctrl/Cmd+P)",
        (MenuAutoUpdate, Lang::En) => "Check for updates automatically",
        (MenuAutoUpdate, Lang::Ko) => "자동 업데이트 확인",
        (ToastUpdateDownloading, Lang::En) => "DOWNLOADING UPDATE...",
        (ToastUpdateDownloading, Lang::Ko) => "업데이트 다운로드 중...",
        (ToastUpdateFailed, Lang::En) => "UPDATE FAILED",
        (ToastUpdateFailed, Lang::Ko) => "업데이트 실패",
        (ToastHotkeyFailed, Lang::En) => "MIDDLE CLICK · HOTKEY UNAVAILABLE",
        (ToastHotkeyFailed, Lang::Ko) => "단축키 사용 불가 · 가운데 클릭",
    }
}

// ---- formatted strings ------------------------------------------------------

/// Tray-menu entry for the clipboard panel, with the live hotkey label
/// (e.g. "WIN+SHIFT+V") as the Windows menu accelerator column.
pub fn menu_clipboard(lang: Lang, hotkey: &str) -> String {
    match lang {
        Lang::En => format!("Clipboard history\t{hotkey}"),
        Lang::Ko => format!("클립보드 히스토리\t{hotkey}"),
    }
}

/// Settings-menu entry for the panel hotkey: shows the live chord; choosing it
/// cycles to the next preset (see [`crate::hotkey::next_preset`]).
pub fn menu_hotkey(lang: Lang, hotkey: &str) -> String {
    match lang {
        Lang::En => format!("Change panel hotkey: {}", if hotkey.is_empty() { "unavailable" } else { hotkey }),
        Lang::Ko => format!("패널 단축키 변경: {}", if hotkey.is_empty() { "사용 불가" } else { hotkey }),
    }
}

/// First-run hint shown by the pet (until the panel is first opened): the live
/// hotkey chord that opens the clipboard history.
pub fn first_run_hint(lang: Lang, hotkey: &str) -> String {
    let hotkey = if hotkey.is_empty() {
        match lang {
            Lang::En => "middle click",
            Lang::Ko => "가운데 클릭",
        }
    } else {
        hotkey
    };
    match lang {
        Lang::En => format!("Clipboard: {hotkey}"),
        Lang::Ko => format!("클립보드: {hotkey}"),
    }
}

/// The panel meta-line size badge for a large clip, localized so the unit
/// reads natively instead of a hardcoded Latin "K".
pub fn fmt_clip_size(lang: Lang, kib: f32) -> String {
    match lang {
        Lang::En => format!("{kib:.1}K"),
        Lang::Ko => format!("{kib:.1}KB"),
    }
}

/// Toast when the background check finds a newer release.
pub fn update_available(lang: Lang, ver: &str) -> String {
    match lang {
        Lang::En => format!("NEW VERSION v{ver}!"),
        Lang::Ko => format!("새 버전 v{ver}!"),
    }
}

/// Tray-menu entry that downloads the found update and restarts (Windows).
pub fn menu_update(lang: Lang, ver: &str) -> String {
    match lang {
        Lang::En => format!("Update to v{ver} and restart"),
        Lang::Ko => format!("v{ver} 업데이트 후 재시작"),
    }
}

pub fn cleared_clips(lang: Lang, n: usize) -> String {
    match lang {
        Lang::En => format!("CLEARED {n} CLIPS"),
        Lang::Ko => format!("클립 {n}개 지움"),
    }
}

/// Toast shown when the configured panel hotkey could not be registered (e.g.
/// Windows reserves Win+Shift+V for clipboard history) and the fallback chord
/// took over — so the displayed label stops looking like a silent mismatch
/// with the saved setting.
pub fn hotkey_fallback(lang: Lang, wanted: &str, used: &str) -> String {
    match lang {
        Lang::En => {
            format!("{wanted} unavailable — using {used} (clipboard history or another app owns it)")
        }
        Lang::Ko => format!(
            "{wanted} 단축키를 사용할 수 없어 {used}로 대체했습니다 (클립보드 기록 또는 다른 앱이 사용 중)"
        ),
    }
}

/// Footer line of the panel: clip count and pinned count.
pub fn clip_count(lang: Lang, total: usize, pinned: usize) -> String {
    match lang {
        Lang::En => format!("{total} CLIPS - {pinned} PINNED"),
        Lang::Ko => format!("클립 {total}개 - 고정 {pinned}개"),
    }
}

/// Short relative timestamp for clip rows ("now", "5m", "2h", "3d").
pub fn time_ago(lang: Lang, secs: u64) -> String {
    let (n, unit_en, unit_ko) = if secs < 60 {
        return match lang {
            Lang::En => "NOW".to_string(),
            Lang::Ko => "방금".to_string(),
        };
    } else if secs < 3600 {
        (secs / 60, "M", "분")
    } else if secs < 86_400 {
        (secs / 3600, "H", "시간")
    } else {
        (secs / 86_400, "D", "일")
    };
    match lang {
        Lang::En => format!("{n}{unit_en}"),
        Lang::Ko => format!("{n}{unit_ko}"),
    }
}

/// Body of the native About dialog. `hotkey` is the live panel hotkey label.
pub fn about_text(
    lang: Lang,
    version: &str,
    hotkey: &str,
    clips: usize,
) -> String {
    match lang {
        Lang::En => format!(
            "ClipCat v{version}\n\nA desktop cat that manages your clipboard \
             with local history.\n\nStored \
             clips: {clips}\n\n- Copy anywhere: the cat eats a fish and saves the clip\n\
             - {hotkey} or middle-click: clipboard history\n- Click a clip: paste it \
             back with its original formatting (or use \"...\" to paste as plain text)\n\
             - Choose a cat from the menu (A on portable)\n\nEverything stays on this PC; the only network use is an \
             optional daily GitHub check for new versions (toggle in this menu)."
        ),
        Lang::Ko => format!(
            "ClipCat v{version}\n\n클립보드를 로컬에서 관리하는 데스크탑 \
             고양이.\n\n저장된 클립: {clips}개\n\n\
             - 어디서든 복사 → 고양이가 생선을 먹고 클립을 저장\n- {hotkey} 또는 \
             휠클릭 → 클립보드 히스토리\n- 클립 클릭 → 원본 서식 그대로 붙여넣기 \
             (\"...\"로 텍스트만 붙여넣기 가능)\n- 메뉴에서 고양이 선택 (portable: A)\n\n모든 데이터는 이 PC에만 \
             저장됩니다. 네트워크는 GitHub 새 버전 확인에만 쓰입니다(이 메뉴에서 끌 수 \
             있음)."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lang_codes_round_trip() {
        for lang in [Lang::En, Lang::Ko] {
            assert_eq!(Lang::from_code(lang.code()), Some(lang));
        }
        assert_eq!(Lang::from_code("fr"), None);
    }

    #[test]
    fn every_message_has_both_translations() {
        use Msg::*;
        let all = [
            MenuCapturePause,
            MenuSize,
            SizeSmall,
            SizeNormal,
            SizeLarge,
            MenuAccessory,
            AccNone,
            AccRedScarf,
            AccGlasses,
            AccBlueBeanie,
            AccHeadphones,
            AccGoldCrown,
            AccWizardHat,
            AccSprout,
            AccLuckyClover,
            AccPudding,
            MenuSound,
            SoundOff,
            SoundEvents,
            SoundAll,
            MenuWindowLevel,
            WinLevelTop,
            WinLevelNormal,
            WinLevelHide,
            MenuLock,
            MenuLanguage,
            MenuAutostart,
            MenuLoginStart,
            Cancel,
            MenuAbout,
            MenuGithub,
            MenuExit,
            PanelTitle,
            SearchHint,
            TagEditHint,
            TagEditKeys,
            TipTags,
            ImageClip,
            ToastTagsSaved,
            ToastTagsInvalid,
            PanelEmpty,
            PanelNoMatch,
            FooterKeys,
            MenuAutoClose,
            MenuPasteOnSelect,
            ToastCopied,
            ToastPasteOn,
            ToastPasteOff,
            ToastDeleted,
            ToastRestored,
            ToastClearConfirm,
            ToastCapturePaused,
            ToastCaptureOn,
            ToastAutoCloseOn,
            ToastAutoCloseOff,
            PastePermissionTitle,
            PastePermissionBody,
            ToastPastedPlain,
            TipView,
            TipFilter,
            TipPause,
            TipResume,
            TipClear,
            TipLang,
            TipClose,
            TipPin,
            TipUnpin,
            MenuAutoUpdate,
            ToastUpdateDownloading,
            ToastUpdateFailed,
            ToastHotkeyFailed,
        ];
        for msg in all {
            assert!(!t(Lang::En, msg).is_empty());
            assert!(!t(Lang::Ko, msg).is_empty());
        }
        for lang in [Lang::En, Lang::Ko] {
            assert!(menu_clipboard(lang, "WIN+SHIFT+V").contains("WIN+SHIFT+V"));
            assert!(about_text(lang, "2.1.0", "WIN+SHIFT+V", 4).contains("WIN+SHIFT+V"));
            assert!(update_available(lang, "2.1.0").contains("v2.1.0"));
            assert!(menu_update(lang, "2.1.0").contains("v2.1.0"));
            let fb = hotkey_fallback(lang, "WIN+SHIFT+V", "CTRL+SHIFT+V");
            assert!(fb.contains("WIN+SHIFT+V") && fb.contains("CTRL+SHIFT+V"));
        }
    }

    #[test]
    fn time_ago_buckets() {
        assert_eq!(time_ago(Lang::En, 5), "NOW");
        assert_eq!(time_ago(Lang::En, 90), "1M");
        assert_eq!(time_ago(Lang::Ko, 7200), "2시간");
        assert_eq!(time_ago(Lang::En, 200_000), "2D");
    }

    #[test]
    fn clip_size_unit_is_localized() {
        assert_eq!(fmt_clip_size(Lang::En, 2.0), "2.0K");
        assert_eq!(fmt_clip_size(Lang::Ko, 2.0), "2.0KB");
    }
}

/// AI workbench strings are kept here with the rest of the application UI.
#[derive(Clone, Copy)]
pub enum AiText {
    Title,
    Entry,
    Project,
    NewProject,
    Rename,
    ProjectName,
    ProjectsIcon,
    Tags,
    Request,
    Code,
    Errors,
    Constraints,
    Add,
    SaveFavorite,
    FavoriteName,
    Variable,
    Review,
    Confirm,
    Back,
    Clear,
    History,
    Findings,
    Sensitive,
    Image,
    Help,
    Keys,
    EditKeys,
    Limit,
    Added,
    Invalid,
    Unfilled,
    Empty,
    Copied,
    Adding,
    Warning,
    Cancel,
    SaveFailed,
    Token,
    Bearer,
    Assignment,
    PrivateKey,
}
pub fn ai(lang: Lang, msg: AiText) -> &'static str {
    let (en, ko) = match msg {
        AiText::Title => ("AI workbench", "AI 요청 작업대"),
        AiText::Entry => ("AI workbench · Ctrl+B", "AI 작업대 · Ctrl+B"),
        AiText::Project => ("Switch project", "프로젝트 전환"),
        AiText::NewProject => ("Create project", "프로젝트 만들기"),
        AiText::Rename => ("Rename project", "프로젝트 이름 바꾸기"),
        AiText::ProjectsIcon => ("P", "P"),
        AiText::ProjectName => ("Project", "프로젝트"),
        AiText::Tags => ("Tray default tags", "트레이 기본 태그"),
        AiText::Request => ("Request", "요청"),
        AiText::Code => ("Related code", "관련 코드"),
        AiText::Errors => ("Errors", "오류"),
        AiText::Constraints => ("Constraints", "제약"),
        AiText::Add => ("+ Select clips from history", "+ 히스토리에서 클립 선택"),
        AiText::SaveFavorite => ("★ Save request as template", "★ 요청을 템플릿으로 저장"),
        AiText::FavoriteName => (
            "Template name (request is its body)",
            "템플릿 이름 (현재 요청을 본문으로 저장)",
        ),
        AiText::Variable => ("Fill variable", "변수 채우기"),
        AiText::Review => ("Review & prepare safe copy", "검사 후 안전한 복사 준비"),
        AiText::Confirm => ("Confirm: copy reviewed text", "확인: 검토한 텍스트 복사"),
        AiText::Back => ("← Back", "← 돌아가기"),
        AiText::Clear => (
            "Remove all tray clips (originals kept)",
            "트레이 클립 모두 비우기 (원본 보존)",
        ),
        AiText::History => ("← Clipboard history", "← 클립보드 히스토리"),
        AiText::Findings => ("Replacements", "치환 내역"),
        AiText::Sensitive => ("Possible secret", "비밀정보 의심"),
        AiText::Image => (
            "[Image: attach the original separately]",
            "[이미지: 원본을 별도로 첨부하세요]",
        ),
        AiText::Help => (
            "Select an action below. Templates use {task}, {file}, {check}.",
            "아래 작업을 선택하세요. 템플릿: {작업 내용}, {대상 파일}, {검증 명령}",
        ),
        AiText::Keys => (
            "Enter: action · ←→: section · Ctrl+P/Z: move · Del: remove",
            "Enter 실행 · ←→ 섹션 · Ctrl+P/Z 순서 · Del 제거",
        ),
        AiText::EditKeys => (
            "PgUp/PgDn/Home/End · Enter save · Esc cancel",
            "PgUp/PgDn/Home/End · Enter 저장 · Esc 취소",
        ),
        AiText::Limit => (
            "Tray limit reached: 40 clips / 256 KiB per project.",
            "프로젝트 제한: 40개 / 총 256 KiB에 도달했습니다.",
        ),
        AiText::Added => (
            "Added to tray. Keep selecting or Ctrl+B to return.",
            "트레이에 추가했습니다. 계속 선택하거나 Ctrl+B로 돌아가세요.",
        ),
        AiText::Invalid => (
            "Invalid input or storage limit reached.",
            "입력이 올바르지 않거나 저장 한도에 도달했습니다.",
        ),
        AiText::Unfilled => (
            "Fill all template variables before reviewing.",
            "검사 전에 모든 템플릿 변수를 채우세요.",
        ),
        AiText::Empty => (
            "Add a request or clips first.",
            "요청 또는 클립을 먼저 추가하세요.",
        ),
        AiText::Copied => (
            "Reviewed copy ready. Originals preserved.",
            "검토한 사본을 복사했습니다. 원본은 보존됩니다.",
        ),
        AiText::Adding => (
            "Click clips to add · Ctrl+B: return to AI tray",
            "클립 클릭으로 추가 · Ctrl+B: AI 트레이로 돌아가기",
        ),
        AiText::Warning => (
            "Local pattern check only. Review for missed secrets before sharing.",
            "로컬 패턴 검사입니다. 공유 전 누락된 비밀정보를 확인하세요.",
        ),
        AiText::Token => ("token", "토큰"),
        AiText::Bearer => ("Bearer", "Bearer"),
        AiText::Assignment => ("assignment", "할당 값"),
        AiText::PrivateKey => ("private key", "개인 키"),
        AiText::SaveFailed => (
            "Could not save the tray. Changes remain in memory; retry on exit.",
            "트레이를 저장하지 못했습니다. 변경은 메모리에 유지되며 종료 시 재시도합니다.",
        ),
        AiText::Cancel => ("Cancel editing", "편집 취소"),
    };
    if lang == Lang::Ko {
        ko
    } else {
        en
    }
}

/// Localized character name; personas describe fictional app characters.
pub fn cat_name(lang: Lang, kind: crate::cat::CatKind) -> &'static str {
    let rows = [
        ("Ragdoll", "랙돌"),
        ("Birman", "버만"),
        ("Siamese", "샴"),
        ("Bombay", "봄베이"),
        ("RagaMuffin", "라가머핀"),
        ("Persian", "페르시안"),
        ("Turkish Angora", "터키시 앙고라"),
        ("American Curl", "아메리칸 컬"),
        ("Munchkin", "먼치킨"),
        ("British Shorthair", "브리티시 쇼트헤어"),
        ("Russian Blue", "러시안 블루"),
        ("Tuxedo pattern", "턱시도 무늬"),
    ];
    let row = rows[kind as usize];
    match lang {
        Lang::En => row.0,
        Lang::Ko => row.1,
    }
}

/// Localized character description; personas describe fictional app characters.
pub fn cat_description(lang: Lang, kind: crate::cat::CatKind) -> &'static str {
    let rows = [
        (
            "Blue eyes, plush coat and a white face V.",
            "푸른 눈, 풍성한 털과 얼굴의 흰 V 무늬.",
        ),
        (
            "Blue eyes, dark points and white gloves.",
            "푸른 눈, 포인트 배색과 흰 장갑.",
        ),
        (
            "A slim body, large ears and blue eyes.",
            "가는 몸, 큰 귀와 푸른 눈.",
        ),
        (
            "A sleek black coat and copper eyes.",
            "매끈한 검정 털과 구리빛 눈.",
        ),
        (
            "A plush tabby coat and broad face.",
            "풍성한 태비 털과 넓은 얼굴.",
        ),
        (
            "Long cream fur, round face and small ears.",
            "긴 크림색 털, 둥근 얼굴과 작은 귀.",
        ),
        (
            "A slender white cat with a flowing tail.",
            "가는 흰 몸과 길고 풍성한 꼬리.",
        ),
        (
            "Tabby fur and ears that curl backward.",
            "태비 털과 뒤로 말린 귀.",
        ),
        (
            "Short legs with a full-sized body.",
            "짧은 다리와 정상 크기의 몸.",
        ),
        (
            "Round cheeks, dense blue fur and copper eyes.",
            "둥근 볼, 조밀한 블루 털과 구리빛 눈.",
        ),
        (
            "A slender silver-blue cat with green eyes.",
            "날렵한 은빛 청회색 몸과 녹색 눈.",
        ),
        (
            "A black-and-white coat pattern, not a breed.",
            "품종이 아닌 검정·흰색 털무늬 유형.",
        ),
    ];
    let row = rows[kind as usize];
    match lang {
        Lang::En => row.0,
        Lang::Ko => row.1,
    }
}

/// Localized character persona; personas describe fictional app characters.
pub fn cat_persona(lang: Lang, kind: crate::cat::CatKind) -> &'static str {
    let rows = [
        (
            "A relaxed hunter who lowers a paw to collect.",
            "느긋하게 몸을 낮춰 앞발로 확보하는 사냥꾼.",
        ),
        (
            "A tidy observer who collects with both paws.",
            "두 앞발로 단정하게 받는 관찰자.",
        ),
        (
            "A quick scout with a precise reach.",
            "빠르고 정확하게 뻗는 정찰대원.",
        ),
        (
            "A quiet guardian with a compact pounce.",
            "짧고 힘 있게 확보하는 조용한 경비원.",
        ),
        (
            "A warm host who gathers a catch close.",
            "생선을 포근히 끌어안는 다정한 주인.",
        ),
        (
            "An unhurried gourmet with a small paw gesture.",
            "작은 앞발 동작을 즐기는 느긋한 미식가.",
        ),
        (
            "An elegant dancer with a flowing reach.",
            "유연하게 손을 뻗는 우아한 무용수.",
        ),
        (
            "A curious inventor who scoops with one paw.",
            "한 발로 떠받치는 호기심 많은 발명가.",
        ),
        (
            "A cheerful explorer with a quick low reach.",
            "낮고 빠르게 확보하는 쾌활한 탐험가.",
        ),
        (
            "A composed clerk who collects without fuss.",
            "담담하게 한 발로 받는 태연한 실무자.",
        ),
        (
            "A careful archivist with a precise pull.",
            "확인한 뒤 정확히 당기는 신중한 기록 담당.",
        ),
        (
            "A sly butler with a casual paw swipe.",
            "무심하게 앞발로 슬쩍 확보하는 능청스러운 집사.",
        ),
    ];
    let row = rows[kind as usize];
    match lang {
        Lang::En => row.0,
        Lang::Ko => row.1,
    }
}

/// Explicit character-selection controls; character metadata is localized separately.
#[derive(Clone, Copy)]
pub enum PickerText { Title, Appearance, Persona, Idle, Copy, Sleep, Petting, Apply, Close, Hint, Error }
pub fn picker(lang: Lang, text: PickerText) -> &'static str {
    use PickerText::*;
    match (text, lang) {
        (Title, Lang::En) => "Choose a cat", (Title, Lang::Ko) => "고양이 선택",
        (Appearance, Lang::En) => "Appearance", (Appearance, Lang::Ko) => "외형",
        (Persona, Lang::En) => "Character", (Persona, Lang::Ko) => "캐릭터 설정",
        (Idle, Lang::En) => "Idle", (Idle, Lang::Ko) => "평상",
        (Copy, Lang::En) => "Copy", (Copy, Lang::Ko) => "복사 반응",
        (Sleep, Lang::En) => "Sleep", (Sleep, Lang::Ko) => "수면",
        (Petting, Lang::En) => "Petting", (Petting, Lang::Ko) => "쓰다듬기",
        (Apply, Lang::En) => "Choose this cat", (Apply, Lang::Ko) => "함께하기",
        (Close, Lang::En) => "Close", (Close, Lang::Ko) => "닫기",
        (Hint, Lang::En) => "All cats are free · 1–4 preview · Enter to choose",
        (Hint, Lang::Ko) => "모든 고양이 자유 선택 · 1–4 미리보기 · Enter로 함께하기",
        (Error, Lang::En) => "Could not load this cat", (Error, Lang::Ko) => "고양이를 불러오지 못했습니다",
    }
}

pub fn retention_label(lang: Lang, days: u16) -> String {
    match (lang, days) {
        (Lang::En, 0) => "Unlimited".into(),
        (Lang::Ko, 0) => "무기한".into(),
        (Lang::En, 1) => "1 day".into(),
        (Lang::En, _) => format!("{days} days"),
        (Lang::Ko, _) => format!("{days}일"),
    }
}

pub fn retention_title(lang: Lang) -> &'static str {
    match lang { Lang::En => "Keep unpinned clips", Lang::Ko => "고정하지 않은 항목 보관 기간" }
}

pub fn exclusion_title(lang: Lang) -> &'static str {
    match lang { Lang::En => "Exclude copies from apps", Lang::Ko => "복사 수집에서 제외할 앱" }
}

pub fn source_status(lang: Lang, name: &str, excluded: bool) -> String {
    match (lang, excluded) {
        (Lang::En, true) => format!("{name} · excluded"),
        (Lang::En, false) => format!("{name} · capture enabled"),
        (Lang::Ko, true) => format!("{name} · 수집 제외"),
        (Lang::Ko, false) => format!("{name} · 수집 허용"),
    }
}

#[derive(Clone, Copy)]
pub enum QueueText {
    ImageUnsupported,
    Failed,
    Full,
    Excluded,
    TextOnly,
    NextKey,
    ShortcutFailed,
    QueueEmpty,
    QueueCompleted,
    Pasted,
    Target,
}

pub fn queue_text(lang: Lang, msg: QueueText) -> &'static str {
    use QueueText::*;
    match (lang, msg) {
        (Lang::En, ImageUnsupported) => "Queued images require Windows native. Item kept.",
        (Lang::Ko, ImageUnsupported) => "이미지는 Windows 네이티브에서 붙여넣으세요. 항목을 유지합니다.",
        (Lang::En, Failed) => "Paste failed. The item is still queued.",
        (Lang::Ko, Failed) => "붙여넣기에 실패했습니다. 항목은 대기 중입니다.",
        (Lang::En, Target) => "Focus the destination, then press the queue shortcut.",
        (Lang::Ko, Target) => "대상 창에서 대기열 단축키를 누르세요.",
        (Lang::En, Full) => "Queue full (16 items)",
        (Lang::Ko, Full) => "대기열이 가득 찼습니다 (16개)",
        (Lang::En, Excluded) => "Capture privacy settings prevent adding this clip.",
        (Lang::Ko, Excluded) => "수집 보호 설정으로 이 항목을 추가할 수 없습니다.",
        (Lang::En, TextOnly) => "Combine requires one or more text clips.",
        (Lang::Ko, TextOnly) => "합치려면 텍스트 항목만 선택하세요.",
        (Lang::En, ShortcutFailed) if cfg!(target_os = "macos") || cfg!(all(windows, not(feature = "portable")))
            => "Unavailable · F7 change · Enter paste",
        (Lang::Ko, ShortcutFailed) if cfg!(target_os = "macos") || cfg!(all(windows, not(feature = "portable")))
            => "사용 불가 · F7 변경 · Enter 붙여넣기",
        (Lang::En, ShortcutFailed) => "Unavailable · F7 change shortcut",
        (Lang::Ko, ShortcutFailed) => "사용 불가 · F7로 단축키 변경",
        (Lang::En, QueueEmpty) => "Back F2 to add items",
        (Lang::Ko, QueueEmpty) => "목록 F2에서 항목을 추가하세요",
        (Lang::En, QueueCompleted) => "All pasted · F5 replay · F7 change",
        (Lang::Ko, QueueCompleted) => "모두 붙여넣음 · F5 다시 · F7 변경",
        (Lang::En, Pasted) => "Done",
        (Lang::Ko, Pasted) => "완료",
        (Lang::En, NextKey) => "Next paste · change F7",
        (Lang::Ko, NextKey) => "다음 붙여넣기 · 변경 F7",
    }
}

pub fn queue_button(lang: Lang, key: crate::panel::NavKey, open: bool) -> &'static str {
    use crate::panel::NavKey::*;
    let (en, ko) = match key {
        QueueView if open => ("Back F2", "목록 F2"),
        QueueView => ("Queue F2", "대기열 F2"),
        QueueAdd => ("Add/remove F3", "추가/제거 F3"),
        Left => ("Earlier ←", "앞으로 ←"),
        Right => ("Later →", "뒤로 →"),
        Delete => ("Remove Del", "제거 Del"),
        QueueReset => ("Clear F4", "비우기 F4"),
        Enter => ("Next Enter", "다음 Enter"),
        QueueReplay => ("Replay F5", "다시 F5"),
        QueueCombine => ("Combine F6", "합치기 F6"),
        _ => ("", ""),
    };
    if lang == Lang::Ko {
        ko
    } else {
        en
    }
}

pub fn queue_progress(lang: Lang, pending: usize, total: usize) -> String {
    match lang {
        Lang::En => format!("Queue · {pending}/{total} remaining"),
        Lang::Ko => format!("대기열 · {pending}/{total} 남음"),
    }
}

pub fn queue_target(lang: Lang, shortcut: &str) -> String {
    match lang {
        Lang::En => format!("Focus target · {shortcut}"),
        Lang::Ko => format!("대상으로 이동 · {shortcut}"),
    }
}

#[cfg(all(windows, not(feature = "portable")))]
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub(crate) enum ImageTextMessage { Actions, Busy, Ready, Empty, Unavailable, Failed, Missing, Restricted, Preview, CopySelection, SelectAll }
#[cfg(all(windows, not(feature = "portable")))]
pub(crate) fn image_text_message(lang: Lang, msg: ImageTextMessage) -> &'static str {
    use ImageTextMessage::*;
    match (lang, msg) {
        (Lang::En, CopySelection) => "Copy",
        (Lang::Ko, CopySelection) => "복사",
        (Lang::En, SelectAll) => "Select all",
        (Lang::Ko, SelectAll) => "모두 선택",
        (Lang::En, Preview) => "Recognized image text",
        (Lang::Ko, Preview) => "인식한 이미지 글자",
        (Lang::En, Actions) => "F8 Read · F9 Preview · F10 Copy text",
        (Lang::Ko, Actions) => "F8 인식 · F9 미리보기 · F10 글자 복사",
        (Lang::En, Busy) => "Reading image text…",
        (Lang::Ko, Busy) => "이미지 글자를 인식하는 중…",
        (Lang::En, Ready) => "Image text ready · F9 preview",
        (Lang::Ko, Ready) => "글자 인식 완료 · F9 미리보기",
        (Lang::En, Empty) => "No text found · F8 retry",
        (Lang::Ko, Empty) => "찾은 글자가 없습니다 · F8 재시도",
        (Lang::En, Unavailable) => "Windows OCR unavailable. Check installed OCR languages and app package.",
        (Lang::Ko, Unavailable) => "Windows 글자 인식을 사용할 수 없습니다. 설치된 인식 언어와 앱 패키지를 확인하세요.",
        (Lang::En, Failed) => "Image recognition failed · F8 retry",
        (Lang::Ko, Failed) => "글자 인식 실패 · F8 재시도",
        (Lang::En, Missing) => "Press F8 to recognize image text first",
        (Lang::Ko, Missing) => "먼저 F8을 눌러 이미지 글자를 인식하세요",
        (Lang::En, Restricted) => "Recognition blocked by capture privacy settings",
        (Lang::Ko, Restricted) => "수집 개인정보 설정으로 글자 인식이 차단되었습니다",
    }
}
