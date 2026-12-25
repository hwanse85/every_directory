// 부서 기본 설정 시험. 파일 위치를 환경 변수로 정하므로 다른 시험과 프로세스를 나눠 쓴다.
use every_directory_lib::{desktop::DesktopSettings, dispatch, preferences::PreferenceStore, settings_file, store::Engine};
use serde_json::json;

// 저장한 설정이 없는 첫 실행은 부서에서 정한 값으로 시작하고, 사용자가 저장한 뒤에는 그 값을 따른다.
#[test]
fn first_run_starts_from_the_department_defaults() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    std::fs::create_dir(base.join("공유 문서")).unwrap();
    let folders = [base.join("공유 문서"), base.join("꺼진 서버")];
    let file = base.join("every-directory-defaults.json");
    let settings = json!({"app":"every-directory","format":1,"folders":folders,"preferences":{"contentSearch":true,"fontScale":120,"searchDelay":1},"desktop":{"startInTray":true},"screen":{"theme":"dark"}});
    std::fs::write(&file, settings.to_string()).unwrap();
    std::env::set_var("EVERY_DIRECTORY_DEFAULTS", &file);

    let data = base.join("data");
    let engine = Engine::new(data.clone()).unwrap();
    let store = PreferenceStore::load(&data).unwrap();
    let mut first = store.value.lock().unwrap().clone();
    assert_eq!((first.content_search, first.font_scale, first.search_delay), (true, 120, 80), "범위를 벗어난 값은 원래 기본값을 쓴다");
    let desktop = settings_file::initial(DesktopSettings { auto_start: false, ..Default::default() }, "desktop", |_| true);
    assert_eq!((desktop.start_in_tray, desktop.auto_start), (true, false), "정하지 않은 값은 그대로 둔다");
    let read = dispatch(&engine, "settingsRead", json!({})).unwrap();
    assert_eq!(read["settings"]["screen"]["theme"], "dark");
    assert_eq!((&read["folders"][0]["found"], &read["folders"][1]["found"]), (&json!(true), &json!(false)));
    assert_eq!(settings_file::defaults_path(), Some(file.as_path()));

    first.font_scale = 100;
    store.save(first).unwrap();
    assert_eq!(PreferenceStore::load(&data).unwrap().value.lock().unwrap().font_scale, 100);
}
