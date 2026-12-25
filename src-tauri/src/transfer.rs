// 복사와 이동. 이름이 겹치면 먼저 알려 주고, 고른 방법대로 바꾸거나 둘 다 두거나 건너뛴다.
use crate::{
    operations::{copy_target, explain, move_unused, rename_new, unused, validate_name},
    store::{millis, Engine},
    trash,
    undo::{Change, Log},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

// 이름이 겹칠 때의 처리 방법
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Choice {
    // 아무것도 바꾸지 않고 겹치는 항목을 알려 준다.
    Ask,
    // 있던 파일을 휴지통으로 보내고 새 파일을 둔다. 폴더끼리는 합친다.
    Replace,
    // 새 항목에 번호를 붙여 둘 다 둔다.
    Both,
    Skip,
}

// 겹치는 항목마다 고른 방법(원본 경로 → 방법). 없는 항목은 all을 따른다.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Conflict {
    pub all: Option<Choice>,
    pub each: HashMap<String, Choice>,
}

// 옮길 항목 하나. replace면 대상 자리의 파일을 휴지통으로 보낸 뒤 옮긴다.
struct Plan {
    source: PathBuf,
    target: PathBuf,
    replace: bool,
}

// 겹치는 두 항목을 사용자가 비교할 수 있게 크기와 수정 시각을 담는다.
fn describe(source: &Path, target: &Path) -> Value {
    let info = |path: &Path| fs::metadata(path).map_or(Value::Null, |metadata| json!({"directory": metadata.is_dir(), "size": metadata.len(), "modified": millis(metadata.modified())}));
    json!({"key": source, "name": target.file_name().map(|name| name.to_string_lossy()), "source": info(source), "target": info(target)})
}

// 같은 이름의 폴더를 합친다. 안쪽 항목을 하나씩 계획에 넣고 같은 이름의 파일은 바꾼다.
fn merge(source: &Path, target: &Path, plans: &mut Vec<Plan>) -> Result<(), String> {
    let mut reserved = HashSet::new();
    for item in fs::read_dir(source).map_err(|e| e.to_string())? {
        let from = item.map_err(|e| e.to_string())?.path();
        let kind = fs::symlink_metadata(&from).map_err(|e| e.to_string())?.file_type();
        if kind.is_symlink() {
            return Err("심볼릭 링크는 파일 작업에서 제외합니다.".into());
        }
        let to = target.join(from.file_name().ok_or("파일명이 없습니다.")?);
        match fs::symlink_metadata(&to) {
            Err(_) => plans.push(Plan { source: from, target: to, replace: false }),
            Ok(there) if there.is_dir() && kind.is_dir() => merge(&from, &to, plans)?,
            Ok(there) if there.is_file() && kind.is_file() => plans.push(Plan { source: from, target: to, replace: true }),
            // 파일과 폴더의 이름이 같으면 어느 쪽도 없애지 않고 둘 다 둔다.
            Ok(_) => plans.push(Plan { target: copy_target(&from, target, &mut reserved)?, source: from, replace: false }),
        }
    }
    Ok(())
}

// 모두 옮겨 비어 있게 된 원본 폴더를 안쪽부터 지운다. 남은 것이 있는 폴더는 지워지지 않는다.
fn sweep(folder: &Path, log: &mut Log) {
    for item in fs::read_dir(folder).into_iter().flatten().flatten() {
        if item.file_type().is_ok_and(|kind| kind.is_dir()) {
            sweep(&item.path(), log);
        }
    }
    if fs::remove_dir(folder).is_ok() {
        log.add(Change::Removed(folder.into()));
    }
}

// 대상 자리를 비우고 준비한 항목을 놓는다. 놓지 못하면 비운 파일을 제자리로 돌린다.
fn place(engine: &Engine, plan: &Plan, log: &mut Log, put: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let kept = if plan.replace { Some(trash::put(engine, &plan.target, false)?) } else { None };
    if let Err(error) = put(&plan.target) {
        if let Some(kept) = &kept {
            trash::restore(kept).map_err(|failed| format!("{error}; 바꾸려던 파일은 휴지통에 있습니다: {failed}"))?;
        }
        return Err(error);
    }
    if let Some(kept) = kept {
        log.add(Change::Trashed(kept));
    }
    Ok(())
}

// 원본을 모두 임시 폴더에 복사한 뒤 한꺼번에 제자리로 옮긴다. 복사하다 실패하면 아무것도 바뀌지 않는다.
fn copy(engine: &Engine, plans: &[Plan], destination: &Path, log: &mut Log) -> Result<(), String> {
    if plans.is_empty() {
        return Ok(());
    }
    let staging = tempfile::Builder::new().prefix(".ed-work-").tempdir_in(destination).map_err(|e| e.to_string())?;
    let mut names = HashSet::new();
    let copies: Vec<(PathBuf, PathBuf)> = plans
        .iter()
        .enumerate()
        .map(|(number, plan)| {
            let name = plan.target.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let name = if names.insert(name.to_lowercase()) { name } else { format!("{number}-{name}") };
            (plan.source.clone(), staging.path().join(name))
        })
        .collect();
    // Windows에서는 전체를 한 번에 넘겨 진행률과 취소 버튼이 있는 창 하나로 보여 준다.
    #[cfg(windows)]
    crate::windows_file_ops::transfer(&copies, false)?;
    #[cfg(not(windows))]
    for (source, output) in &copies {
        crate::operations::copy_node(source, output)?;
    }
    for (plan, (_, output)) in plans.iter().zip(&copies) {
        place(engine, plan, log, |target| move_unused(output, target))?;
        log.add(Change::Created(plan.target.clone()));
    }
    Ok(())
}

// 같은 드라이브에서는 바로 옮기고, 다른 드라이브로 가는 항목은 복사가 끝난 뒤에만 원본을 정리한다.
fn shift(engine: &Engine, plans: Vec<Plan>, destination: &Path, log: &mut Log) -> Result<(), String> {
    let mut far = vec![];
    for plan in plans {
        let mut crosses = false;
        let moved = place(engine, &plan, log, |target| {
            rename_new(&plan.source, target).map_err(|error| {
                crosses = error.kind() == std::io::ErrorKind::CrossesDevices;
                explain(error, &plan.source, target)
            })
        });
        match moved {
            Ok(()) => log.add(Change::Moved(vec![(plan.source, plan.target)])),
            Err(_) if crosses => far.push(plan),
            Err(error) => return Err(error),
        }
    }
    if far.is_empty() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        let _ = destination;
        let mut kept = vec![];
        for plan in &far {
            if plan.replace {
                kept.push(trash::put(engine, &plan.target, false)?);
            }
        }
        let pairs: Vec<_> = far.iter().map(|plan| (plan.source.clone(), plan.target.clone())).collect();
        let result = crate::windows_file_ops::transfer(&pairs, true);
        // 취소하면 일부만 옮겨질 수 있다. 실제로 옮겨진 항목만 적고 나머지는 제자리로 돌린다.
        for item in kept {
            if unused(&item.original).is_ok() {
                trash::restore(&item)?;
            } else {
                log.add(Change::Trashed(item));
            }
        }
        for (source, target) in pairs {
            log.touched.extend([source.clone(), target.clone()]);
            if target.exists() && !source.exists() {
                log.add(Change::Moved(vec![(source, target)]));
            }
        }
        result
    }
    #[cfg(not(windows))]
    {
        copy(engine, &far, destination, log)?;
        for plan in &far {
            log.add(Change::Trashed(trash::put(engine, &plan.source, false)?));
        }
        Ok(())
    }
}

// 고른 항목을 대상 폴더로 복사하거나 옮긴다. 이름이 겹치고 방법을 정하지 않았으면 겹치는 목록만 돌려준다.
pub fn run(engine: &Engine, sources: &[PathBuf], destination: &Path, moving: bool, conflict: &Conflict, log: &mut Log) -> Result<Value, String> {
    let mut plans = vec![];
    let mut conflicts = vec![];
    let mut merged = vec![];
    let mut reserved = HashSet::new();
    let mut skipped = 0;
    for source in sources {
        if source.is_dir() && destination.starts_with(source) {
            return Err("원본 폴더 내부로 복사하거나 이동할 수 없습니다.".into());
        }
        let name = source.file_name().ok_or("드라이브 전체는 복사하거나 옮길 수 없습니다.")?.to_string_lossy();
        validate_name(&name)?;
        let target = destination.join(&*name);
        let here = source.parent() == Some(destination);
        if moving && here {
            continue;
        }
        let taken = reserved.contains(&name.to_lowercase());
        if !taken && unused(&target).is_ok() {
            reserved.insert(name.to_lowercase());
            plans.push(Plan { source: source.clone(), target, replace: false });
            continue;
        }
        // 같은 폴더에 복사하거나 고른 항목끼리 이름이 같으면 묻지 않고 번호를 붙인다.
        let choice = if here || taken { Choice::Both } else { conflict.each.get(&*source.to_string_lossy()).copied().or(conflict.all).unwrap_or(if moving { Choice::Ask } else { Choice::Both }) };
        let same_kind = source.is_dir() == target.is_dir();
        match choice {
            Choice::Skip => skipped += 1,
            Choice::Ask if conflict.all != Some(Choice::Ask) => return Err(format!("이미 존재하는 이름입니다: {}", target.display())),
            Choice::Ask => conflicts.push(describe(source, &target)),
            Choice::Replace if same_kind => {
                reserved.insert(name.to_lowercase());
                if source.is_dir() {
                    merge(source, &target, &mut plans)?;
                    merged.push(source.clone());
                } else {
                    plans.push(Plan { source: source.clone(), target, replace: true });
                }
            }
            // 파일과 폴더의 이름이 같으면 바꾸지 않고 둘 다 둔다.
            Choice::Replace | Choice::Both => plans.push(Plan { source: source.clone(), target: copy_target(source, destination, &mut reserved)?, replace: false }),
        }
    }
    if !conflicts.is_empty() {
        return Ok(json!({"count": 0, "conflicts": conflicts}));
    }
    if moving {
        shift(engine, plans, destination, log)?;
        for folder in merged {
            sweep(&folder, log);
        }
    } else {
        copy(engine, &plans, destination, log)?;
    }
    Ok(json!({"count": sources.len() - skipped, "skipped": skipped}))
}
