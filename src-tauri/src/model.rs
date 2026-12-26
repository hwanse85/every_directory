use serde::{Deserialize, Serialize};

// 화면과 Rust에서 공유하는 파일 메타데이터다.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub id: String,
    pub root_id: String,
    pub name: String,
    pub path: String,
    pub parent: String,
    pub kind: String,
    pub extension: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    pub modified: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accessed: Option<u64>,
    #[serde(default)]
    pub readonly: bool,
}
// 사용자가 연결한 폴더와 마지막 인덱싱 상태다.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Root {
    pub id: String,
    pub name: String,
    pub absolute_path: String,
    pub count: usize,
    pub last_indexed: u64,
    pub skipped: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watch_error: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_paths: Vec<String>,
    /// local·network·webdav·cloud·removable. 네트워크 계열은 주기적으로 다시 확인한다.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub volume: String,
    /// 실시간 감시 대신(또는 함께) 다시 확인하는 간격(분).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_minutes: Option<u32>,
    /// 색인하지 않고 탐색창에서 보기만 하는 위치(드라이브·볼륨·홈 폴더).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub browse: bool,
}

// 등록된 폴더 안의 상대 경로만 파일 작업에 사용한다.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    pub root_id: String,
    pub path: String,
}

// 기존 화면과 호환되는 검색 조건이다.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchOptions {
    pub query: String,
    #[serde(default = "normal")]
    pub mode: String,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default = "all")]
    pub category: String,
    #[serde(default)]
    pub root_id: String,
    #[serde(default)]
    pub full_path: bool,
    #[serde(default)] pub show_hidden: bool,
    #[serde(default)] pub show_temporary: bool,
    #[serde(default)] pub show_recycle_bin: bool,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub sort_by: Option<String>,
    #[serde(default)]
    pub descending: bool,
    // 결과가 없을 때 한/영 자판을 바꿔 다시 찾지 않는다(원래 검색어로 찾기).
    #[serde(default)]
    pub no_correct: bool,
    // 연결 폴더(root_id) 안에서 이 폴더와 그 아래만 찾는다.
    #[serde(default)]
    pub folder: Option<String>,
    // 이 시각(밀리초) 뒤에 수정한 항목만 찾는다.
    #[serde(default)]
    pub modified_after: Option<u64>,
    // 이름에 없으면 본문에서도 찾는다.
    #[serde(default)]
    pub search_content: bool,
}

// 지정하지 않은 검색 방식의 기본값을 반환한다.
fn normal() -> String {
    "initials".into()
}
// 지정하지 않은 분류의 기본값을 반환한다.
fn all() -> String {
    "all".into()
}

// 검색 결과와 실제 엔진 처리 시간을 전달한다.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub entries: Vec<Entry>,
    pub total: usize,
    pub elapsed: f64,
    pub partial: bool,
    pub scanned: usize,
    // 한/영 자판을 바꿔 찾았다면 실제로 찾은 검색어
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corrected: Option<String>,
    // 본문 조건을 무엇으로 찾았는지("spotlight": macOS Spotlight)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_source: Option<&'static str>,
    // 본문이 일치한 항목 id → 검색어가 나온 문장
    #[serde(skip_serializing_if = "std::collections::HashMap::is_empty")]
    pub snippets: std::collections::HashMap<String, String>,
}

// 일괄 이름 변경에서 적용할 치환과 번호 규칙이다.
#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameRule {
    pub find: String,
    pub replace: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub preserve_extension: bool,
    pub prefix: String,
    pub suffix: String,
    pub number: bool,
    pub start: usize,
    pub padding: usize,
}

// 원본을 보존하는 이미지 변환 조건이다.
#[derive(Clone, Deserialize)]
pub struct ImageOptions {
    pub width: u32,
    pub height: u32,
    pub fit: String,
    pub format: String,
    pub enlarge: bool,
}

// 파일 작업 요청을 하나의 명확한 자료형으로 전달한다.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Operation {
    pub action: String,
    #[serde(default)]
    pub entries: Vec<Location>,
    pub destination: Option<Location>,
    pub name: Option<String>,
    pub rule: Option<RenameRule>,
    pub trash_id: Option<String>,
    // 알림의 단추로 되돌리거나 건너뛸 작업의 번호. 없으면 마지막 작업이다.
    pub undo_id: Option<u64>,
    pub image: Option<ImageOptions>,
    // 목록으로 이름을 바꾸거나(고른 순서대로) 폴더를 여러 개 만들 때(‘상위/하위’)의 이름들
    #[serde(default)]
    pub names: Vec<String>,
    // 복사·이동할 이름이 겹칠 때의 처리 방법. 없으면 복사는 번호를 붙이고 이동은 멈춘다.
    #[serde(default)]
    pub conflict: crate::transfer::Conflict,
}

// 앱 휴지통에 보관된 원본 위치와 삭제 시각이다.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashItem {
    pub id: String,
    pub root_id: String,
    pub path: String,
    pub name: String,
    pub deleted_at: u64,
}

// 앱 안에서 잘라낸 항목과 운영체제 클립보드가 같은지 확인하는 정보다.
#[derive(Deserialize)]
pub struct FileClipboard {
    pub entries: Vec<Location>,
    pub cut: bool,
}
