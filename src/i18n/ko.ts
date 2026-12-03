// 사용자에게 보이는 문자열. (NFR-0000-06)

import type {
  ApiError,
  DedupeKeep,
  DirectoryStatus,
  Exclusion,
  InvalidReason,
  NameMatch,
  Rejection,
} from "../api/types";

export const ko = {
  appName: "청소",
  nav: { directories: "디렉터리", presets: "프리셋" },
  common: {
    cancel: "취소",
    confirm: "확인",
    save: "저장",
    delete: "삭제",
    loading: "불러오는 중…",
    close: "닫기",
  },
  directories: {
    title: "디렉터리",
    add: "디렉터리 추가",
    empty: "정리할 디렉터리를 추가하세요.",
    emptyHint: "폴더를 이 창에 끌어다 놓아도 됩니다.",
    suggestions: "추천",
    preset: "프리셋",
    noPreset: "없음",
    includeSubdirs: "하위 폴더 포함",
    counting: "계산 중…",
    stats: (files: string, size: string) => `파일 ${files}개 · ${size}`,
    menu: "더 보기",
    rename: "이름 바꾸기",
    reveal: "탐색기에서 열기",
    remove: "리스트에서 제거",
    removeTitle: (alias: string) => `"${alias}"을(를) 리스트에서 제거할까요?`,
    removeBody: "실제 폴더와 파일은 그대로 둡니다.",
    overlapTitle: "이미 등록된 디렉터리와 겹칩니다",
    overlapBody:
      "아래 디렉터리와 포함 관계입니다. 함께 정리하면 같은 파일이 두 번 처리될 수 있습니다. 그래도 추가할까요?",
    addAnyway: "그래도 추가",
    aliasLabel: "표시 이름",
  },
  browser: {
    back: "디렉터리",
    refresh: "새로 고침",
    filter: "이름으로 거르기",
    showExcluded: "제외되는 항목 표시",
    columns: {
      name: "이름",
      kind: "종류",
      size: "크기",
      modified: "수정한 날",
    },
    folder: "폴더",
    other: "기타",
    summary: (files: string, size: string) => `파일 ${files}개 · ${size}`,
    empty: "이 폴더는 비어 있습니다.",
    noMatch: "조건에 맞는 항목이 없습니다.",
    open: "열기",
    reveal: "탐색기에서 보기",
    excluded: {
      hidden: "제외 · 숨김",
      symlink: "제외 · 링크",
      partialDownload: "제외 · 다운로드 중",
    } satisfies Record<Exclusion, string>,
    openDirectory: (alias: string) => `${alias} 내용 보기`,
  },
  status: {
    ok: "",
    missing: "경로 없음",
    notADirectory: "폴더가 아님",
    noPermission: "권한 없음",
  } satisfies Record<DirectoryStatus, string>,
  presets: {
    title: "프리셋",
    add: "새 프리셋",
    newName: "새 프리셋",
    copyName: (name: string) => `${name} (복사본)`,
    builtIn: "기본",
    builtInHint: "기본 제공 프리셋은 수정할 수 없습니다. 복제해서 사용하세요.",
    import: "가져오기",
    export: "내보내기",
    duplicate: "복제",
    revert: "되돌리기",
    name: "이름",
    description: "설명",
    usedBy: "사용 중",
    usedByNone: "연결된 디렉터리 없음",
    unsaved: "저장하지 않은 변경이 있습니다",
    discardTitle: "저장하지 않은 변경을 버릴까요?",
    discard: "버리기",
    deleteTitle: (name: string) => `"${name}" 프리셋을 삭제할까요?`,
    deleteLinked:
      "아래 디렉터리에 연결되어 있습니다. 삭제하면 프리셋 없음 상태가 됩니다.",
    noTasks: "이 프리셋은 아무 작업도 하지 않습니다.",
    select: "프리셋을 선택하세요.",
    taskOrder: "작업은 ① → ② → ③ 순서로 실행됩니다.",
  },
  dedupe: {
    title: "① 중복 파일 제거",
    keep: "남길 파일",
    keepOptions: {
      oldest: "가장 오래된 파일",
      newest: "가장 최근 파일",
      shortestName: "이름이 가장 짧은 파일",
      shallowestPath: "경로가 가장 얕은 파일",
    } satisfies Record<DedupeKeep, string>,
    minSize: "최소 크기 (KB)",
    removal: "제거 방식",
    toTrash: "휴지통으로",
    toArchive: "보관 폴더로",
    archiveFolder: "보관 폴더",
  },
  versions: {
    title: "② 파일 최신화",
    markers: "버전으로 인식할 표기",
    copyNumber: "복사본 번호 — 이름 (1)",
    versionSuffix: "버전 접미사 — _v2, _rev3",
    copyLabel: "복사본 표기 — - 복사본, copy",
    dateSuffix: "날짜 접미사 — _20261203",
    statusSuffix: "상태 접미사 (쉼표로 구분, 비우면 꺼짐)",
    keepPrevious: "직전 버전 추가 보관 (개)",
    removal: "구버전 처리",
    archiveFolder: "보관 폴더",
    stripMarker: "남긴 파일 이름에서 버전 표기 제거",
  },
  classify: {
    title: "③ 파일 자동 분류",
    rules: "규칙 (위에서부터 처음 맞는 것 적용)",
    noRules: "규칙이 없습니다.",
    addRule: "규칙 추가",
    addCondition: "조건 추가",
    removeCondition: "조건 삭제",
    removeRule: "규칙 삭제",
    moveUp: "위로",
    moveDown: "아래로",
    target: "대상 폴더",
    kinds: {
      category: "범주",
      extension: "확장자",
      name: "이름",
      modifiedBefore: "수정일",
      size: "크기",
    },
    nameMatch: {
      contains: "포함",
      startsWith: "시작",
      endsWith: "끝",
    } satisfies Record<NameMatch, string>,
    extensionsHint: "쉼표로 구분 (pdf, docx)",
    daysBefore: "일 이전에 수정",
    minKb: "최소 KB",
    maxKb: "최대 KB",
    categories: "범주와 확장자",
    categoryName: "범주 이름",
    addCategory: "범주 추가",
    removeCategory: "범주 삭제",
    unmatched: "맞는 규칙 없음",
    leave: "그대로 두기",
    moveTo: "폴더로 이동",
    unmatchedFolder: "이동할 폴더",
    onConflict: "같은 이름이 있으면",
    rename: "번호 붙이기",
    skip: "건너뛰기",
    dateSource: "날짜 변수 기준",
    modified: "수정 시각",
    created: "생성 시각",
    skipRecent: "최근 수정 파일 건너뛰기 (분, 0이면 끔)",
  },
  enabled: "켬",
} as const;

const rejection: Record<Rejection, string> = {
  notAbsolute: "절대 경로가 아닙니다.",
  notFound: "경로를 찾을 수 없습니다.",
  notADirectory: "폴더가 아닙니다.",
  noPermission: "이 폴더를 읽을 권한이 없습니다.",
  systemDirectory: "시스템 디렉터리는 등록할 수 없습니다.",
  homeDirectory:
    "홈 디렉터리 자체는 등록할 수 없습니다. 그 안의 폴더를 선택하세요.",
  alreadyRegistered: "이미 등록된 디렉터리입니다.",
};

const invalidReason: Record<InvalidReason, string> = {
  empty: "비어 있습니다.",
  absolute: "절대 경로는 쓸 수 없습니다. 대상 디렉터리 안의 폴더만 지정하세요.",
  escapesDirectory:
    "대상 디렉터리를 벗어나는 경로(. 또는 ..)는 쓸 수 없습니다.",
  forbiddenCharacter: "폴더 이름에 쓸 수 없는 문자가 있습니다.",
  reservedName: "Windows에서 예약된 이름(CON, NUL 등)은 쓸 수 없습니다.",
  unknownVariable: "알 수 없는 변수입니다.",
  unknownCategory: "없는 범주를 가리킵니다.",
  duplicateName: "같은 이름이 이미 있습니다.",
  noConditions: "조건이 하나 이상 필요합니다.",
  invalidRange: "최소값이 최대값보다 큽니다.",
};

/** `classify.rules[2].target` 같은 필드 경로를 사람이 읽을 위치로 바꾼다. */
export function describeField(field: string): string {
  const index = /\[(\d+)\]/.exec(field)?.[1];
  const position = index === undefined ? "" : ` ${Number(index) + 1}번`;
  if (field === "name") return ko.presets.name;
  if (field.startsWith("dedupe"))
    return `${ko.dedupe.title} › ${ko.dedupe.archiveFolder}`;
  if (field.startsWith("versions"))
    return `${ko.versions.title} › ${ko.versions.archiveFolder}`;
  if (field.startsWith("classify.categories"))
    return `${ko.classify.title} › ${ko.classify.categories}${position}`;
  if (field.startsWith("classify.unmatched"))
    return `${ko.classify.title} › ${ko.classify.unmatchedFolder}`;
  if (field.endsWith(".target"))
    return `${ko.classify.title} › 규칙${position} › ${ko.classify.target}`;
  if (field.startsWith("classify.rules"))
    return `${ko.classify.title} › 규칙${position} › 조건`;
  return field;
}

export function describeError(error: unknown): string {
  const e = error as ApiError;
  switch (e?.code) {
    case "rejected":
      return rejection[e.reason];
    case "overlaps":
      return ko.directories.overlapTitle;
    case "directoryNotFound":
      return "디렉터리를 찾을 수 없습니다.";
    case "directoryUnavailable":
      return `디렉터리를 읽을 수 없습니다. (${e.detail})`;
    case "outsideDirectory":
      return "등록한 디렉터리 밖의 경로는 볼 수 없습니다.";
    case "presetNotFound":
      return "프리셋을 찾을 수 없습니다.";
    case "builtInReadOnly":
      return ko.presets.builtInHint;
    case "invalidAlias":
      return "표시 이름을 입력하세요.";
    case "invalidPreset":
      return `${describeField(e.field)}: ${invalidReason[e.reason]}`;
    case "invalidPresetFile":
      return "프리셋 파일이 아니거나 손상되었습니다.";
    case "unsupportedFormat":
      return "이 버전의 앱이 읽을 수 없는 형식입니다. 앱을 업데이트하세요.";
    case "storage":
      return `앱 데이터를 읽거나 쓸 수 없습니다. (${e.detail})`;
    default:
      return `알 수 없는 오류: ${String(error)}`;
  }
}
