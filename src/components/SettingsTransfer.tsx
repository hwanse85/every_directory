import { useRef, useState } from "react";
import { ArrowLeftRight, Building2, Download, LoaderCircle, Upload } from "lucide-react";
import { defaultSettings, describeSettings, pickSettings, readSettings, saveSettings, type SettingSection, type Settings, type SettingsFile } from "../settingsFile";
import { Modal } from "./Modal";

// 설정을 파일로 내보내고 가져오는 단추. 어느 쪽이든 무엇을 옮기는지 보여 주고 고르게 한다.
export function SettingsTransfer({ current, collect, defaultsFile, onImport, notify }: {
  current: Settings;
  collect: () => SettingsFile;
  defaultsFile?: string | null;
  onImport: (file: SettingsFile) => void;
  notify: (message: string, error?: boolean) => void;
}) {
  const [choice, setChoice] = useState<{ file: SettingsFile; sections: SettingSection[]; importing: boolean }>();
  const [busy, setBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);

  // 파일의 내용(없으면 부서 기본 설정)을 읽어 바뀌는 점을 보여 준다.
  async function openFile(content?: string) {
    setBusy(true);
    try {
      const read = await readSettings(current, content);
      if (!read) return notify("부서 기본 설정 파일이 없습니다.", true);
      const sections = describeSettings(read.file, current, read.folders);
      if (!sections.length) return notify("지금 설정과 같아 바꿀 내용이 없습니다.");
      setChoice({ file: read.file, sections, importing: true });
    } catch (cause) {
      notify(cause instanceof Error ? cause.message : String(cause), true);
    } finally {
      setBusy(false);
    }
  }

  // 내보낼 내용을 보여 준다.
  function openExport() {
    const file = collect();
    const sections = describeSettings(file, defaultSettings);
    if (sections.length) setChoice({ file, sections, importing: false });
    else notify("기본값에서 바꾼 설정이나 연결한 폴더가 없어 내보낼 내용이 없습니다.");
  }

  // 고른 내용을 내보내거나 가져온다.
  async function confirm(picked: Set<string>) {
    const file = pickSettings(choice!.file, picked);
    if (choice!.importing) {
      setChoice(undefined);
      return onImport(file);
    }
    try {
      if (!(await saveSettings(file))) return;
      setChoice(undefined);
      notify("설정을 파일로 내보냈습니다.");
    } catch (cause) {
      notify(cause instanceof Error ? cause.message : String(cause), true);
    }
  }

  return (
    <>
      <div className="settings-section-title"><ArrowLeftRight size={16} />설정 옮기기</div>
      <div className="setting-row">
        <span>
          <strong>다른 PC로 설정 옮기기</strong>
          <p>연결 폴더, 기본값에서 바꾼 설정, 화면 구성, 저장한 검색, 즐겨찾기를 파일 하나로 옮깁니다. 최근 검색어·클립보드 이력·파일 내용은 담지 않습니다.</p>
        </span>
        <div className="settings-transfer-buttons">
          <button className="button secondary small" onClick={openExport}><Upload size={13} />내보내기…</button>
          <button className="button secondary small" disabled={busy} onClick={() => input.current?.click()}>{busy ? <LoaderCircle className="spin" size={13} /> : <Download size={13} />}가져오기…</button>
          {defaultsFile && <button className="button secondary small" disabled={busy} title={defaultsFile} onClick={() => void openFile()}><Building2 size={13} />부서 기본 설정…</button>}
          <input
            ref={input}
            type="file"
            accept=".json,application/json"
            hidden
            aria-label="가져올 설정 파일"
            onChange={(event) => {
              const file = event.target.files?.[0];
              // 같은 파일을 다시 골라도 알아채도록 비운다.
              event.target.value = "";
              if (file) void file.text().then(openFile);
            }}
          />
        </div>
      </div>
      {choice && <SettingsPicker {...choice} onConfirm={(picked) => void confirm(picked)} onClose={() => setChoice(undefined)} />}
    </>
  );
}

// 옮길 항목을 묶음별로 보여 주고 고르게 한다. 처음에는 쓸 수 있는 항목을 모두 고른다.
function SettingsPicker({ sections, importing, onConfirm, onClose }: { sections: SettingSection[]; importing: boolean; onConfirm: (picked: Set<string>) => void; onClose: () => void }) {
  const [picked, setPicked] = useState(() => new Set(sections.flatMap((section) => section.items.filter((item) => !item.disabled).map((item) => item.id))));
  // 항목 여러 개를 한 번에 고르거나 뺀다.
  function toggle(ids: string[], on: boolean) {
    setPicked((previous) => new Set(on ? [...previous, ...ids] : [...previous].filter((id) => !ids.includes(id))));
  }
  return (
    <Modal
      title={importing ? "가져올 내용 고르기" : "내보낼 내용 고르기"}
      subtitle={importing ? "고른 항목만 바뀝니다. 설정은 가져온 뒤 되돌릴 수 있습니다." : "설정은 기본값에서 바꾼 것만 담습니다. 내 폴더 아래의 경로에는 계정 이름을 적지 않습니다."}
      onClose={onClose}
    >
      <form className="settings-picker" onSubmit={(event) => { event.preventDefault(); if (picked.size) onConfirm(picked); }}>
        <div className="modal-content">
          {sections.map((section) => {
            const usable = section.items.filter((item) => !item.disabled).map((item) => item.id);
            const count = usable.filter((id) => picked.has(id)).length;
            return (
              <fieldset key={section.title}>
                <legend>
                  <label>
                    <input
                      type="checkbox"
                      aria-label={`${section.title} 모두`}
                      disabled={!usable.length}
                      checked={!!count && count === usable.length}
                      ref={(box) => { if (box) box.indeterminate = count > 0 && count < usable.length; }}
                      onChange={(event) => toggle(usable, event.target.checked)}
                    />
                    {section.title} <small>{count}/{section.items.length}</small>
                  </label>
                </legend>
                {section.items.map((item) => (
                  <label key={item.id} className={item.disabled ? "disabled" : ""}>
                    <input type="checkbox" disabled={item.disabled} checked={picked.has(item.id)} onChange={(event) => toggle([item.id], event.target.checked)} />
                    <strong>{item.label}</strong>
                    <small title={item.detail}>{item.detail}</small>
                  </label>
                ))}
              </fieldset>
            );
          })}
        </div>
        <div className="basket-summary">
          <span>{importing ? "폴더는 가져온 뒤 차례로 연결하고 색인합니다." : "부서 기본 설정으로 쓰는 방법은 도움말의 ‘설정 옮기기’에 있습니다."}</span>
          <button type="button" className="button secondary" onClick={onClose}>취소</button>
          <button className="button primary" data-autofocus disabled={!picked.size}>{importing ? "가져오기" : "내보내기"} ({picked.size}개)</button>
        </div>
      </form>
    </Modal>
  );
}
