use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Mutex};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    pub show_hidden: bool,
    pub show_temporary: bool,
    pub show_recycle_bin: bool,
    pub highlight_matches: bool,
    pub font_scale: u16,
    pub active_pane_accent: String,
    pub default_explorer_view: String,
    pub search_delay: u16,
    pub search_page_size: usize,
    pub quick_full_path: bool,
    pub follow_search_selection: bool,
    pub clipboard_enabled: bool,
    pub clipboard_days: u16,
    pub clipboard_keyword: String,
    pub clipboard_text: bool,
    pub clipboard_images: bool,
    pub clipboard_files: bool,
    pub clipboard_max_mb: u16,
    pub clipboard_excluded_apps: String,
    // 빠른 검색에서 고른 항목을 같은 검색어의 앞 순위로 올린다.
    pub learn_ranking: bool,
    // 빠른 검색 작업 메뉴에 더할 사용자 동작
    pub user_actions: Vec<crate::quick_actions::UserAction>,
    // 문서 본문을 색인해 content: 조건으로 찾는다(기본 꺼짐).
    pub content_search: bool,
    // 빠른 검색에 설치된 앱을 함께 보여 준다(기본 꺼짐).
    pub quick_apps: bool,
    // 빠른 검색에 계산식 결과를 보여 준다(기본 꺼짐).
    pub quick_calculator: bool,
    // 시작할 때 GitHub에서 새 버전을 확인한다(기본 꺼짐).
    pub update_check: bool,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            show_hidden: false,
            show_temporary: false,
            show_recycle_bin: false,
            highlight_matches: true,
            font_scale: 100,
            active_pane_accent: "blue".into(),
            default_explorer_view: "list".into(),
            search_delay: 80,
            search_page_size: 1000,
            quick_full_path: true,
            follow_search_selection: false,
            clipboard_enabled: true,
            clipboard_days: 10,
            clipboard_keyword: "clip".into(),
            clipboard_text: true,
            clipboard_images: true,
            clipboard_files: true,
            clipboard_max_mb: 16,
            clipboard_excluded_apps: "1password.exe;bitwarden.exe;keepass.exe;keepassxc.exe".into(),
            learn_ranking: true,
            user_actions: vec![],
            content_search: false,
            quick_apps: false,
            quick_calculator: false,
            update_check: false,
        }
    }
}
impl Preferences {
    pub fn validate(&self) -> Result<(), String> {
        crate::quick_actions::validate_actions(&self.user_actions)?;
        if !(1..=60).contains(&self.clipboard_days)
            || !(1..=64).contains(&self.clipboard_max_mb)
            || !(90..=140).contains(&self.font_scale)
            || !(40..=500).contains(&self.search_delay)
            || !(100..=1000).contains(&self.search_page_size)
        {
            return Err("설정 범위가 올바르지 않습니다.".into());
        }
        if self.clipboard_keyword.is_empty()
            || self.clipboard_keyword.chars().count() > 32
            || !self
                .clipboard_keyword
                .chars()
                .all(|c| c.is_alphanumeric() || c == '_' || c == '-')
        {
            return Err("키워드는 공백 없이 문자·숫자·_·-로 1~32자 입력해 주세요.".into());
        }
        if self.clipboard_excluded_apps.len() > 4096
            || self.clipboard_excluded_apps.contains(['/', '\\'])
        {
            return Err("제외 앱은 실행 파일 이름을 세미콜론으로 구분해 주세요.".into());
        }
        if !["blue", "violet", "orange", "green"].contains(&self.active_pane_accent.as_str())
            || ![
                "list",
                "grid",
                "compact",
                "content",
                "icons-small",
                "icons-medium",
                "icons-large",
                "icons-extra",
            ]
            .contains(&self.default_explorer_view.as_str())
        {
            return Err("지원하지 않는 화면 설정입니다.".into());
        }
        Ok(())
    }
}
pub struct PreferenceStore {
    pub value: Mutex<Preferences>,
    path: PathBuf,
    pub warning: Mutex<Option<String>>,
}
impl PreferenceStore {
    pub fn load(data: &std::path::Path) -> Result<Self, String> {
        let path = data.join("preferences.json");
        let mut warning = None;
        let valid = |p: &Preferences| p.validate().is_ok();
        // 저장한 설정이 없거나 읽을 수 없을 때 쓰는 값. 부서 기본 설정이 있으면 그 값을 따른다.
        let usual = || crate::settings_file::initial(Preferences::default(), "preferences", valid);
        let value = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes).ok().filter(valid).unwrap_or_else(|| {
                warning = Some("사용자 설정 파일이 손상되어 읽을 수 없는 값은 기본값으로 바꿨습니다. 기존 파일은 저장 전까지 유지됩니다.".into());
                crate::settings_file::merge(usual(), &serde_json::from_slice(&bytes).unwrap_or_default(), valid)
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => usual(),
            Err(e) => return Err(e.to_string()),
        };
        Ok(Self {
            value: Mutex::new(value),
            path,
            warning: Mutex::new(warning),
        })
    }
    pub fn save(&self, next: Preferences) -> Result<Preferences, String> {
        next.validate()?;
        let mut p = self.value.lock().unwrap();
        crate::store::write_json(&self.path, &next)?;
        *p = next.clone();
        *self.warning.lock().unwrap() = None;
        Ok(next)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn defaults_bounds_and_restart() {
        let t = tempfile::tempdir().unwrap();
        let store = PreferenceStore::load(t.path()).unwrap();
        let mut p = Preferences::default();
        assert_eq!(p.clipboard_days, 10);
        assert!(!p.show_hidden);
        p.clipboard_days = 60;
        p.clipboard_keyword = "clips".into();
        store.save(p).unwrap();
        assert_eq!(
            PreferenceStore::load(t.path())
                .unwrap()
                .value
                .lock()
                .unwrap()
                .clipboard_days,
            60
        );
        let mut bad = Preferences::default();
        bad.clipboard_days = 0;
        assert!(store.save(bad).is_err());
        assert_eq!(store.value.lock().unwrap().clipboard_keyword, "clips");
    }

    // 설정 파일이 깨져도 읽을 수 있는 값은 살리고, 저장하기 전까지 원래 파일을 그대로 둔다.
    #[test]
    fn damaged_file_keeps_readable_values() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("preferences.json");
        for (content, days, hidden) in [
            (r#"{"clipboardDays":999,"showHidden":true}"#, 10, true),
            (r#"{"clipboardDays":"열흘","showHidden":true}"#, 10, true),
            (r#"{"clipboardDays":30,"showHidd"#, 10, false),
            ("", 10, false),
        ] {
            std::fs::write(&file, content).unwrap();
            let store = PreferenceStore::load(folder.path()).unwrap();
            let value = store.value.lock().unwrap().clone();
            assert_eq!((value.clipboard_days, value.show_hidden), (days, hidden), "{content}");
            assert!(store.warning.lock().unwrap().is_some());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), content);
        }
    }

    // 이전 버전 설정 파일에 없는 검색 선택 따라가기는 꺼진 값으로 읽는다.
    #[test]
    fn follow_search_selection_defaults_off_for_old_files() {
        let old: Preferences = serde_json::from_str(r#"{"quickFullPath":false}"#).unwrap();
        assert!(!old.follow_search_selection);
        let on: Preferences = serde_json::from_str(r#"{"followSearchSelection":true}"#).unwrap();
        assert!(on.follow_search_selection);
    }
}

pub fn portable_directory() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let parent = executable.parent()?;
    parent
        .join("portable.flag")
        .is_file()
        .then(|| parent.join("portable-data"))
}
