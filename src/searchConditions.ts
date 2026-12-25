import { addressLocation, locationPath } from "./paths";
import type { ConnectedRoot, Location } from "./types";

// 검색 결과를 수정한 때로 좁히는 기간. 빈 값은 전체 기간이다.
export type SearchPeriod = "" | "today" | "week" | "month" | "year";
export const searchPeriods: { id: Exclude<SearchPeriod, "">; name: string; title: string }[] = [
  { id: "today", name: "오늘", title: "오늘 수정한 항목만 보기" },
  { id: "week", name: "7일", title: "최근 7일 안에 수정한 항목만 보기" },
  { id: "month", name: "30일", title: "최근 30일 안에 수정한 항목만 보기" },
  { id: "year", name: "올해", title: "올해 수정한 항목만 보기" },
];

// 저장해 둔 값이 알려진 기간인지 확인한다.
export function normalizePeriod(value: unknown): SearchPeriod {
  return searchPeriods.find((period) => period.id === value)?.id ?? "";
}

// 고른 기간이 시작하는 시각(이 PC 시간의 자정). 오늘을 포함해 센다.
export function periodStart(period: SearchPeriod, now = new Date()): number | undefined {
  if (!period) return undefined;
  if (period === "year") return new Date(now.getFullYear(), 0, 1).getTime();
  const days = { today: 0, week: 6, month: 29 }[period];
  return new Date(now.getFullYear(), now.getMonth(), now.getDate() - days).getTime();
}

// 탐색창에서 보는 폴더를 검색할 수 있는 위치로 바꾼다.
// 색인하지 않는 ‘이 PC’ 위치는 그 폴더를 품은 연결 폴더로 바꾸고, 없으면 undefined를 준다.
export function searchableLocation(location: Location, roots: ConnectedRoot[], places: ConnectedRoot[]): Location | undefined {
  if (roots.some((root) => root.id === location.rootId)) return location;
  const place = places.find((root) => root.id === location.rootId);
  if (!place) return undefined;
  try {
    return addressLocation(locationPath(place, location.path), roots, "");
  } catch {
    return undefined;
  }
}
