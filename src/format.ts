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
