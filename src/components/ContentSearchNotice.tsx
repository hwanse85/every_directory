import { useEffect, useRef, useState } from "react";
import { LoaderCircle } from "lucide-react";
import type { IndexClient } from "../client";
import { updatePreferences, usePreferences } from "../preferences";
import type { ContentStatus } from "../types";

// 본문 찾기를 처음 켤 때 무엇을 하는지 알리고, 켠 뒤에는 색인이 끝날 때까지 진행 상황을 보여 준다.
export function ContentSearchNotice({ client, onCancel, onReading, onReady, onError }: { client: IndexClient; onCancel: () => void; onReading: (reading: boolean) => void; onReady: () => void; onError: (message: string) => void }) {
  const { preferences } = usePreferences();
  const enabled = preferences.contentSearch;
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState<ContentStatus>();
  const ready = useRef(onReady);
  ready.current = onReady;
  // 본문을 아직 다 읽지 않았는지 결과 화면에 알린다.
  const reading = enabled && !!status && (status.loading || status.pending > 0);
  useEffect(() => {
    onReading(reading);
    return () => onReading(false);
  }, [reading, onReading]);
  useEffect(() => {
    if (!enabled) return;
    let alive = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let before = false;
    // 불러오는 중인지와 남은 문서 수를 읽는다. 다 읽으면 결과를 한 번 더 찾게 하고, 그 뒤에는 드물게만 확인한다.
    const read = async () => {
      const next = await client.request<ContentStatus>("contentStatus").catch(() => undefined);
      if (!alive) return;
      const reading = !!next && (next.loading || next.pending > 0);
      setStatus(next);
      if (before && !reading) ready.current();
      before = reading;
      timer = setTimeout(() => void read(), next?.loading ? 300 : reading ? 1000 : 5000);
    };
    void read();
    return () => { alive = false; clearTimeout(timer); };
  }, [client, enabled]);
  if (enabled) {
    if (!reading) return null;
    return (
      <div className="search-corrected" role="status">
        <LoaderCircle size={12} className="spin" />
        <span>{status.loading
          ? "저장해 둔 문서 본문을 불러오는 중입니다. 다 불러오면 자동으로 다시 찾습니다."
          : `문서 본문을 읽는 중입니다(남은 문서 ${status.pending.toLocaleString()}개). 지금까지 읽은 문서에서 먼저 찾습니다.`}</span>
      </div>
    );
  }
  return (
    <div className="search-corrected" role="group" aria-label="본문 찾기 켜기">
      <span>한글·워드·엑셀·파워포인트·PDF·텍스트 문서의 내용을 <strong>이 PC에만</strong> 색인해 본문으로도 찾습니다. 처음 한 번은 시간이 걸립니다.</span>
      <button disabled={busy} onClick={() => {
        setBusy(true);
        void updatePreferences({ ...preferences, contentSearch: true }).catch((cause) => onError(String(cause))).finally(() => setBusy(false));
      }}>{busy ? "켜는 중…" : "본문 찾기 켜기"}</button>
      <button disabled={busy} onClick={onCancel}>취소</button>
    </div>
  );
}
