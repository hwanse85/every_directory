use crate::{
    model::{Entry, Location, SearchOptions},
    store::{now, write_json, Engine},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

// 파일과 폴더의 즐겨찾기 및 최근 열기 위치를 저장한다.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickItem {
    pub root_id: String,
    pub path: String,
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub opened_at: u64,
}

// 빠른 검색에서 어떤 검색어로 어떤 항목을 골랐는지 기록한다(학습형 순위).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pick {
    pub query: String,
    pub root_id: String,
    pub path: String,
    pub count: u32,
    pub last: u64,
}

// 두 창이 공유하는 업무 바로가기와 검색 기록이다.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QuickAccess {
    pub initialized: bool,
    pub favorites: Vec<QuickItem>,
    pub opened: Vec<QuickItem>,
    pub recent: Vec<String>,
    pub picks: Vec<Pick>,
    // 여러 폴더에서 모아 둔 항목(모음)
    pub basket: Vec<QuickItem>,
}

// 한 번에 다룰 수 있는 파일 수와 같게 둔다.
const BASKET_LIMIT: usize = 200;

// 고른 기록은 이만큼만 남기고 오래 쓰지 않은 것부터 지운다.
const PICK_LIMIT: usize = 1000;

// 검색어와 고른 항목을 기록한다. 같은 쌍은 횟수와 마지막 시각만 갱신한다.
fn record_pick(access: &mut QuickAccess, query: &str, item: &QuickItem) {
    let query = crate::search::normalize(query.trim());
    if query.is_empty() || query.chars().count() > 128 {
        return;
    }
    if let Some(pick) = access
        .picks
        .iter_mut()
        .find(|p| p.query == query && p.root_id == item.root_id && p.path == item.path)
    {
        pick.count = pick.count.saturating_add(1);
        pick.last = now();
        return;
    }
    if access.picks.len() >= PICK_LIMIT {
        if let Some(oldest) = access.picks.iter().enumerate().min_by_key(|(_, p)| p.last).map(|(i, _)| i) {
            access.picks.swap_remove(oldest);
        }
    }
    access.picks.push(Pick { query, root_id: item.root_id.clone(), path: item.path.clone(), count: 1, last: now() });
}

// 현재 검색어와 앞부분이 이어지는 기록을 골라 항목별 순위 가산점(작을수록 앞)을 만든다.
// 같은 검색어로 자주·최근에 고른 항목일수록 앞선다.
pub fn learned(access: &QuickAccess, query: &str) -> Vec<(String, usize)> {
    let query = crate::search::normalize(query.trim());
    if query.is_empty() {
        return vec![];
    }
    let mut matched: Vec<&Pick> = access
        .picks
        .iter()
        .filter(|p| p.query.starts_with(&query) || query.starts_with(&p.query))
        .collect();
    matched.sort_by(|a, b| {
        (b.query == query)
            .cmp(&(a.query == query))
            .then(b.count.cmp(&a.count))
            .then(b.last.cmp(&a.last))
    });
    let mut boosts: Vec<(String, usize)> = vec![];
    for pick in matched {
        let id = format!("{}:{}", pick.root_id, pick.path);
        if !boosts.iter().any(|(old, _)| old == &id) {
            boosts.push((id, boosts.len()));
        }
        if boosts.len() >= 50 {
            break;
        }
    }
    boosts
}

// 위치의 현재 파일 정보를 디스크에서 읽는다.
pub fn entry(engine: &Engine, location: &Location) -> Result<Entry, String> {
    let root = engine.root_by_id(&location.root_id).ok_or("연결되지 않은 폴더입니다.")?;
    if location.path.is_empty() {
        return Ok(Entry { id: format!("{}:", root.id), root_id: root.id, path: String::new(), parent: String::new(), name: root.name, kind: "directory".into(), extension: String::new(), size: None, modified: 0, hidden: false, created: None, accessed: None, readonly: false });
    }
    // 네트워크 폴더는 끊겼을 때 오래 멈출 수 있어 색인에 있는 정보를 먼저 쓴다.
    if crate::store::remote(&root) {
        let store = engine.store.lock().unwrap();
        if let Some((table, record)) = store.index.table(&root.id).and_then(|table| Some((table, table.find(&location.path)?))) {
            return Ok(table.entry(record));
        }
    }
    let path = engine.resolve(location)?;
    let metadata = std::fs::metadata(&path).map_err(|error| error.to_string())?;
    crate::store::entry_metadata(&root, &path, &metadata).ok_or_else(|| "파일 위치가 바뀌었습니다.".into())
}

// 실제로 있는 항목만 바로가기 데이터로 변환한다.
fn item(engine: &Engine, value: Value) -> Result<QuickItem, String> {
    let location: Location = serde_json::from_value(value).map_err(|e| e.to_string())?;
    let e = entry(engine, &location)?;
    Ok(QuickItem {
        root_id: e.root_id,
        path: e.path,
        name: e.name,
        kind: e.kind,
        opened_at: now(),
    })
}

// 중복 없는 검색어를 최근 순으로 제한해 저장한다.
fn record_query(access: &mut QuickAccess, query: &str) {
    let query = query.trim();
    if query.is_empty() || query.chars().count() > 512 {
        return;
    }
    access.recent.retain(|q| q != query);
    access.recent.insert(0, query.to_owned());
    access.recent.truncate(20);
}

// 지금 있는 항목만 즐겨찾기에 더한다. 이미 담긴 항목은 그대로 둔다.
fn add_favorites(engine: &Engine, access: &mut QuickAccess, values: &Value) {
    for value in values.as_array().into_iter().flatten() {
        let Ok(favorite) = item(engine, value.clone()) else { continue };
        if access.favorites.len() < 200 && !access.favorites.iter().any(|f| f.root_id == favorite.root_id && f.path == favorite.path) {
            access.favorites.push(favorite);
        }
    }
}

// 저장한 목록을 읽는다. 손상되었으면 그 파일을 따로 남겨 두고 메인 창에 알린 뒤 빈 목록으로 다시 시작한다.
fn read(engine: &Engine) -> Result<QuickAccess, String> {
    let path = engine.data.join("quick-access.json");
    let bytes = match std::fs::read(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(QuickAccess::default()),
        read => read.map_err(|e| e.to_string())?,
    };
    if let Ok(access) = serde_json::from_slice(&bytes) {
        return Ok(access);
    }
    // 따로 남기지 못했으면 손상된 파일을 빈 목록으로 덮어쓰지 않게 멈춘다. 다음에 읽을 때 다시 해 본다.
    std::fs::rename(&path, engine.data.join("quick-access-damaged.json"))
        .map_err(|e| format!("즐겨찾기와 모음을 저장한 파일(quick-access.json)이 손상되었는데, 따로 남겨 두지 못해 그대로 두었습니다. 다른 프로그램이 이 파일을 쓰고 있지 않은지 확인한 뒤 다시 시도해 주세요. ({e})"))?;
    engine.tell("즐겨찾기와 모음을 저장한 파일이 손상되어 빈 목록으로 다시 시작합니다. 손상된 파일은 앱 데이터 폴더에 quick-access-damaged.json으로 남겨 두었습니다.");
    Ok(QuickAccess::default())
}

// 즐겨찾기 변경과 기록 추가를 직렬화해 창 사이의 덮어쓰기를 막는다.
pub fn request(engine: &Engine, payload: Value) -> Result<Value, String> {
    let _guard = engine.quick_access.lock().unwrap();
    let mut access = read(engine)?;
    let action = payload["action"].as_str().unwrap_or("snapshot");
    match action {
        "snapshot" => {}
        "migrate" => {
            if !access.initialized {
                add_favorites(engine, &mut access, &payload["favorites"]);
                if let Some(recent) = payload["recent"].as_array() {
                    for query in recent.iter().take(20).rev().filter_map(Value::as_str) {
                        record_query(&mut access, query);
                    }
                }
                access.initialized = true;
            }
        }
        "addFavorites" => add_favorites(engine, &mut access, &payload["locations"]),
        "favorite" => {
            let location: Location =
                serde_json::from_value(payload["location"].clone()).map_err(|e| e.to_string())?;
            if let Some(index) = access
                .favorites
                .iter()
                .position(|f| f.root_id == location.root_id && f.path == location.path)
            {
                access.favorites.remove(index);
            } else {
                if access.favorites.len() >= 200 {
                    return Err("즐겨찾기는 200개까지 추가할 수 있습니다.".into());
                }
                access
                    .favorites
                    .push(item(engine, payload["location"].clone())?);
            }
        }
        "opened" => {
            let opened = item(engine, payload["location"].clone())?;
            access
                .opened
                .retain(|f| f.root_id != opened.root_id || f.path != opened.path);
            if payload["learn"].as_bool() != Some(false) {
                record_pick(&mut access, payload["query"].as_str().unwrap_or(""), &opened);
            }
            access.opened.insert(0, opened);
            access.opened.truncate(30);
            record_query(&mut access, payload["query"].as_str().unwrap_or(""));
        }
        "query" => record_query(&mut access, payload["query"].as_str().unwrap_or("")),
        // 모음에 담기: 이미 담긴 항목은 한 번만 두고, 넘치면 하나도 담지 않는다.
        "collect" => {
            for value in payload["locations"].as_array().ok_or("모음에 담을 항목을 선택해 주세요.")? {
                let added = item(engine, value.clone())?;
                if !access.basket.iter().any(|b| b.root_id == added.root_id && b.path == added.path) {
                    access.basket.push(added);
                }
            }
            if access.basket.len() > BASKET_LIMIT {
                return Err(format!("모음에는 {BASKET_LIMIT}개까지 담을 수 있습니다. 필요 없는 항목을 빼고 다시 담아 주세요."));
            }
        }
        "discard" => {
            let locations: Vec<Location> = serde_json::from_value(payload["locations"].clone()).map_err(|e| e.to_string())?;
            access.basket.retain(|b| !locations.iter().any(|l| l.root_id == b.root_id && l.path == b.path));
        }
        "clearBasket" => access.basket.clear(),
        "clearRecent" => {
            access.opened.clear();
            access.recent.clear();
            access.picks.clear();
        }
        _ => return Err("지원하지 않는 바로가기 작업입니다.".into()),
    }
    if action != "snapshot" {
        write_json(&engine.data.join("quick-access.json"), &access)?;
    }
    serde_json::to_value(access).map_err(|e| e.to_string())
}

// 색인에서 최근에 수정한 문서를 최신순으로 구한다. 이미 보여 주는 항목은 뺀다.
fn recent_documents(engine: &Engine, shown: &[Entry]) -> Result<Vec<Entry>, String> {
    let options: SearchOptions = serde_json::from_value(json!({"query": "", "category": "document", "limit": 24})).map_err(|e| e.to_string())?;
    let found = engine.store.lock().unwrap().index.search(&options)?;
    Ok(found.entries.into_iter().filter(|entry| shown.iter().all(|old| old.id != entry.id)).take(12).collect())
}

// 끊긴 위치는 제외하고 바로가기 순서대로 현재 파일 정보를 반환한다. recent면 최근 수정한 문서도 함께 준다.
pub fn suggestions(engine: &Engine, recent: bool) -> Result<Value, String> {
    let (access, warning) = match request(engine, json!({})) {
        Ok(access) => (access, None),
        Err(error) => (json!(QuickAccess::default()), Some(error)),
    };
    let mut entries = Vec::new();
    for value in access["favorites"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(access["opened"].as_array().into_iter().flatten())
    {
        let location: Location =
            serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        if let Ok(e) = entry(engine, &location) {
            if !entries.iter().any(|old: &Entry| old.id == e.id) {
                entries.push(e);
            }
        }
        if entries.len() >= 12 {
            break;
        }
    }
    let recent = if recent { recent_documents(engine, &entries)? } else { vec![] };
    Ok(json!({"access":access, "entries":entries, "recent":recent, "roots":engine.roots(), "warning":warning}))
}
