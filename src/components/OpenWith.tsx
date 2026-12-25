import { AppWindow } from "lucide-react";
import type { AppChoice, FileEntry } from "../types";
import { Modal } from "./Modal";

// 파일을 열 앱을 고르는 창(macOS). Windows는 운영체제의 연결 프로그램 창을 쓴다.
export function OpenWith({ entry, apps, onChoose, onClose }: { entry: FileEntry; apps: AppChoice[]; onChoose: (app: AppChoice) => void; onClose: () => void }) {
  return (
    <Modal title="다른 앱으로 열기" subtitle={entry.name} onClose={onClose}>
      <div className="modal-content app-choices">
        {apps.map((app, index) => (
          <button key={app.path} data-autofocus={index === 0 || undefined} title={app.path} onClick={() => onChoose(app)}>
            <AppWindow size={16} />
            {/* 이름이 같은 앱(다른 버전)은 있는 곳을 함께 보여 준다. */}
            <span>{app.name}{apps.some((other) => other !== app && other.name === app.name) && <small>{app.path}</small>}</span>
            {app.default && <small>기본 앱</small>}
          </button>
        ))}
        {!apps.length && <p>이 파일을 열 수 있는 앱을 찾지 못했습니다.</p>}
      </div>
    </Modal>
  );
}
