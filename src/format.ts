const UNITS = ["B", "KB", "MB", "GB", "TB"];

/** 1536 → "1.5KB" */
export function formatBytes(bytes: number): string {
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 || value >= 100 ? 0 : 1;
  return `${value.toFixed(digits)}${UNITS[unit]}`;
}

/** 로컬 시간대 기준 "2026-11-12" */
export function formatDate(ms: number): string {
  const date = new Date(ms);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** 로컬 시간대 기준 "2026-11-12 18:20" */
export function formatDateTime(ms: number): string {
  const date = new Date(ms);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${formatDate(ms)} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** 걸린 시간. 1분 미만은 초, 그 이상은 분과 초. */
export function formatDuration(ms: number): string {
  const seconds = Math.max(0, Math.round(ms / 1000));
  if (seconds < 60) return `${seconds}초`;
  const minutes = Math.floor(seconds / 60);
  return seconds % 60 === 0 ? `${minutes}분` : `${minutes}분 ${seconds % 60}초`;
}

export function formatCount(count: number): string {
  return count.toLocaleString("ko-KR");
}

/** "pdf, .Docx ,," → ["pdf", ".Docx"]. 정리는 코어가 한다. */
export function splitList(text: string): string[] {
  return text
    .split(",")
    .map((item) => item.trim())
    .filter((item) => item !== "");
}
