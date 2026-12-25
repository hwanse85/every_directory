import type { ReactNode } from "react";
import { locationLabel, locationPath } from "../paths";
import type { ConnectedRoot, FileEntry } from "../types";
import { FileIcon, formatSize } from "./FileIcon";

const dateFormat = new Intl.DateTimeFormat("ko-KR", { year: "numeric", month: "long", day: "numeric", weekday: "short", hour: "2-digit", minute: "2-digit", hour12: false });

// 수정한 날짜를 요일까지 읽기 쉽게 적는다.
export function modifiedText(entry: FileEntry): string {
  return entry.modified ? dateFormat.format(entry.modified) : "날짜 모름";
}

// 모음·버전 창에서 파일 하나의 이름·위치·수정한 날짜·크기를 한 줄로 보여 준다.
export function FileRow({ entry, root, marks, children }: { entry: FileEntry; root?: ConnectedRoot; marks?: ReactNode; children: ReactNode }) {
  return (
    <li className="picked-file" data-path={entry.path}>
      <FileIcon entry={entry} />
      <span className="picked-name" title={locationPath(root, entry.path)}>
        <strong>{entry.name}{marks}</strong>
        <small>{locationLabel(root, entry.parent)}</small>
      </span>
      <span className="picked-detail">
        <span>{modifiedText(entry)}</span>
        <small>{entry.kind === "directory" ? "폴더" : formatSize(entry.size)}</small>
      </span>
      <span className="picked-buttons">{children}</span>
    </li>
  );
}
