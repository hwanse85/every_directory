import { useState } from "react";
import type { ConflictChoice, ConflictItem } from "../types";
import { formatSize } from "./FileIcon";
import { Modal } from "./Modal";

type Answer = Exclude<ConflictChoice, "ask">;
// 항목마다 고를 수 있게 목록에 보여 줄 수. 수천 개가 겹쳐도 창이 느려지지 않게 한다.
const SHOWN = 300;
const labels: Record<Answer, string> = { replace: "바꾸기", both: "둘 다 보관", skip: "건너뛰기" };

// 폴더끼리 겹치면 바꾸지 않고 내용을 합친다.
function label(answer: Answer, item: ConflictItem): string {
  return answer === "replace" && item.source?.directory && item.target?.directory ? "합치기" : labels[answer];
}

// 크기와 수정 시각을 한 줄로 보여 주고, 두 항목 가운데 더 최근에 고친 쪽을 표시한다.
function Side({ title, item, side }: { title: string; item: ConflictItem; side: "source" | "target" }) {
  const info = item[side];
  const other = item[side === "source" ? "target" : "source"];
  const newer = !!info?.modified && !!other?.modified && info.modified > other.modified;
  return (
    <span className="conflict-side">
      <small>{title}</small>
      <span>
        {info ? `${info.directory ? "폴더" : formatSize(info.size)} · ${info.modified ? new Date(info.modified).toLocaleString("ko-KR") : "시각 모름"}` : "정보를 읽을 수 없음"}
        {newer && <b> 더 최신</b>}
      </span>
    </span>
  );
}

// 복사·이동할 폴더에 같은 이름이 있을 때 항목마다 또는 한꺼번에 처리 방법을 고르게 한다.
export function ConflictDialog({ items, moving, onAnswer }: {
  items: ConflictItem[];
  moving: boolean;
  onAnswer: (choices?: Record<string, ConflictChoice>) => void;
}) {
  const many = items.length > 1;
  const [each, setEach] = useState<Record<string, Answer>>({});
  const every = (answer: Answer) => onAnswer(Object.fromEntries(items.map((item) => [item.key, answer])));
  return (
    <Modal
      title={many ? `같은 이름이 ${items.length.toLocaleString()}개 있습니다` : "같은 이름이 이미 있습니다"}
      subtitle={`${moving ? "이동" : "복사"}하기 전에 처리 방법을 골라 주세요. 아직 바뀐 파일은 없습니다.`}
      className="conflict-dialog"
      onClose={() => onAnswer()}
    >
      <div className="modal-content">
        <ul className="conflict-list" aria-label="이름이 겹친 항목">
          {items.slice(0, SHOWN).map((item) => (
            <li key={item.key}>
              <strong>{item.name}</strong>
              {many && (
                <select aria-label={`${item.name} 처리 방법`} value={each[item.key] ?? "both"} onChange={(event) => setEach({ ...each, [item.key]: event.target.value as Answer })}>
                  {(Object.keys(labels) as Answer[]).map((answer) => <option key={answer} value={answer}>{label(answer, item)}</option>)}
                </select>
              )}
              <Side title="가져오는 항목" item={item} side="source" />
              <Side title="이미 있는 항목" item={item} side="target" />
            </li>
          ))}
        </ul>
        {items.length > SHOWN && <p className="modal-footnote">처음 {SHOWN}개만 보입니다. 나머지 {(items.length - SHOWN).toLocaleString()}개는 아래 단추로 한꺼번에 정하며, 따로 고르고 진행하면 둘 다 보관합니다.</p>}
        <p className="modal-footnote">
          바꾸기를 고르면 이미 있던 파일은 휴지통에 보관하며, 끝난 뒤 실행 취소로 되돌릴 수 있습니다. 폴더끼리는 내용을 합치고 겹치는 파일만 바꿉니다. 휴지통이 없는 네트워크 드라이브라면 완전히 지우기 전에 Windows가 다시 묻습니다.
        </p>
      </div>
      <footer className="modal-footer conflict-buttons">
        <button className="button secondary" onClick={() => onAnswer()}>취소</button>
        <button className="button secondary" onClick={() => every("skip")}>{many ? "모두 건너뛰기" : "건너뛰기"}</button>
        <button className="button secondary" onClick={() => every("replace")}>{many ? "모두 바꾸기" : label("replace", items[0])}</button>
        {many && Object.keys(each).length > 0
          ? <button className="button primary" onClick={() => onAnswer(Object.fromEntries(items.map((item) => [item.key, each[item.key] ?? "both"])))}>고른 대로 진행</button>
          : <button className="button primary" data-autofocus onClick={() => every("both")}>{many ? "모두 둘 다 보관" : "둘 다 보관"}</button>}
      </footer>
    </Modal>
  );
}
