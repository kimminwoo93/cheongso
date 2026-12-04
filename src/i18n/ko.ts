// 사용자에게 보이는 문자열. (NFR-0000-06)

import type {
  ApiError,
  DedupeKeep,
  DirectoryStatus,
  Exclusion,
  SkipDirectory,
  SkipReason,
  InvalidReason,
  NameMatch,
  Rejection,
} from "../api/types";

export const ko = {
  appName: "청소",
  nav: {
    directories: "디렉터리",
    presets: "프리셋",
    history: "이력",
    settings: "설정",
  },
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
    cleanAll: "전체 정리",
    quickRun: (count: string) => `빠른 실행 (${count})`,
    quickRunTitle: "미리보기 없이 바로 실행할까요?",
    quickRunBody: (count: string) =>
      `아래 디렉터리 ${count}개를 살펴본 뒤, 무엇이 바뀔지 미리 보여주지 않고 바로 정리합니다. 프리셋대로 파일을 옮기고 이름을 바꾸며, 치울 파일은 보관 폴더로 보냅니다. 이 변경들은 이력에서 되돌릴 수 있습니다. 휴지통으로 보낼 파일이 있거나 변경이 100건을 넘으면 실행하지 않고 미리보기를 보여줍니다. "확인 필요"로 표시될 항목은 건드리지 않습니다.`,
    quickRunConfirm: "바로 실행",
    cleanSelected: (count: string) => `선택 정리 (${count})`,
    select: (alias: string) => `${alias} 선택`,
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
  clean: {
    run: "정리",
    needsPreset: "프리셋을 먼저 연결하세요",
    lastRun: (when: string, done: string) =>
      `마지막 실행: ${when} · ${done}건 정리`,
    lastRunNone: "마지막 실행: 없음",
    lastRunUndone: { partly: "일부 되돌림", all: "되돌림" },
    reclaimed: (size: string) => `${size} 확보`,
    scanning: "살펴보는 중",
    rescanning: "다시 살펴보는 중",
    quickStopped: (reasons: string) =>
      `빠른 실행을 멈췄습니다. ${reasons} 아직 아무것도 바꾸지 않았습니다. 아래 내용을 확인하고 실행하세요.`,
    quickStopOverlap: "함께 고른 디렉터리가 서로 겹칩니다.",
    quickStopTrash: (count: string) =>
      `휴지통으로 보낼 파일이 ${count}개 있고, 휴지통으로 보낸 파일은 앱에서 되돌릴 수 없습니다.`,
    quickStopMany: (count: string, limit: string) =>
      `변경이 ${count}건으로 ${limit}건을 넘습니다.`,
    quickReviewLeft: (count: string) =>
      `확인이 필요한 ${count}건은 실행하지 않고 그대로 두었습니다. 평소처럼 정리를 열어 미리보기에서 정하세요.`,
    quickUnmoved: (count: string) =>
      `대상 폴더에 같은 이름이 있거나 폴더를 만들 수 없어서 ${count}건은 옮기지 않았습니다.`,
    readOnlyHint:
      "저장하지 않은 프리셋으로 살펴본 결과입니다. 여기서는 고치거나 실행할 수 없고, 파일은 그대로입니다.",
    presetForRun: "프리셋",
    presetForRunLabel: (alias: string) => `${alias}: 이번 실행에 쓸 프리셋`,
    presetSwap: "이 프리셋으로 다시 살펴보기",
    presetTemporary: "이번 실행만",
    presetForRunHint:
      "이 디렉터리를 다시 살펴봅니다. 여기서 고친 내용과 꺼 둔 작업은 사라지고, 디렉터리 사이의 중복은 다시 찾아야 합니다. 디렉터리에 연결된 프리셋은 그대로입니다.",
    scanFiles: (count: string) => `파일 ${count}개 확인`,
    hashing: (done: string, total: string) => `내용 비교 ${done} / ${total}`,
    cancel: "취소",
    cancelling: "취소하는 중…",
    planTitle: "정리 계획",
    planTotal: (count: string) => `${count}건`,
    overlap: (outer: string, inner: string) =>
      `${outer} 안에 ${inner}이(가) 있습니다. 같은 파일이 두 계획에 들어 있을 수 있습니다. 먼저 처리되어 달라진 파일은 건너뜁니다.`,
    taskCount: (title: string, count: string) => `${title} ${count}`,
    crossTitle: "디렉터리 사이의 중복",
    crossHint:
      "서로 다른 디렉터리에 같은 내용의 파일이 있는지 찾습니다. 각 디렉터리 안의 중복 제거가 남기는 파일끼리 비교합니다.",
    crossFind: "디렉터리 사이의 중복 찾기",
    crossNone: "디렉터리 사이에 중복이 없습니다.",
    crossSummary: (count: string) =>
      `${count}개 파일을 정리합니다. 위쪽 디렉터리의 파일을 남기고, 치우는 파일은 그 파일이 있던 디렉터리의 중복 처리 방식을 따릅니다.`,
    crossStale:
      "디렉터리를 제외하거나 중복 제거를 고치면 이 결과는 지워집니다. 그때는 다시 찾아 주세요.",
    crossSearching: "디렉터리 사이의 중복을 찾는 중",
    nothingToDo: "정리할 항목 없음",
    excludedDirectory: "이번 실행에서 제외",
    reviewCount: (count: string) => `확인 필요 ${count}`,
    expand: (alias: string) => `${alias} 상세 보기`,
    showDetails: "상세 보기",
    hideDetails: "접기",
    includeTask: (title: string) => `${title} 실행`,
    taskOff: "이번 실행에서 끔",
    duration: (text: string) => `소요 시간 ${text}`,
    directoryResult: (done: string) => `${done}건 정리`,
    skippedCount: (count: string) => `건너뜀 ${count}`,
    failedCount: (count: string) => `실패 ${count}`,
    exportText: "리포트 내보내기",
    exportCsv: "CSV로 내보내기",
    exported: "리포트를 저장했습니다.",
    reportName: "청소-리포트",
    report: {
      started: "시작",
      cancelled: "중간에 취소됨",
      problems: "문제 항목",
      skippedDirectories: "건너뛴 디렉터리",
      columns: [
        "디렉터리",
        "작업",
        "동작",
        "결과",
        "사유",
        "원래 경로",
        "옮긴 경로",
        "크기(바이트)",
      ],
      done: "완료",
      pending: "결과 확인 안 됨",
    },
    dedupeTitle: "중복 파일 제거",
    versionsTitle: "파일 최신화",
    versionGroupTitle: (name: string, count: string) =>
      `${name} · ${count}개 버전`,
    needsReview: "확인 필요",
    reviewHint: (latest: string, later: string) =>
      `이름으로는 ${latest}이(가) 최신이지만 ${later}이(가) 더 나중에 수정되었습니다.`,
    renameHint: (from: string, to: string) =>
      `남긴 파일의 이름을 바꿉니다: ${from} → ${to}`,
    order: (order: string) => `순서 ${order}`,
    modified: (when: string) => `수정 ${when}`,
    created: (when: string) => `생성 ${when}`,
    nothingVersions: "정리할 구버전이 없습니다.",
    classifyTitle: "자동 분류",
    nothingClassify: "옮길 파일이 없습니다.",
    movesSummary: (count: string) => `${count}개 파일 이동`,
    newFoldersSummary: (count: string) => `폴더 ${count}개 새로 만듦`,
    unmatchedSummary: (count: string) =>
      `규칙에 맞지 않아 남는 파일 ${count}개`,
    recentSummary: (count: string) => `최근 수정되어 건너뛴 파일 ${count}개`,
    folderTitle: (folder: string, count: string) => `${folder}/ (${count})`,
    newFolder: "새 폴더",
    moveLabel: (name: string) => `${name} 옮기기`,
    renamedHint: "같은 이름이 있어 이름 변경",
    skippedHint: "같은 이름이 있어 옮기지 않음",
    blockedHint: "대상 폴더 이름의 파일이나 링크가 있어 옮길 수 없음",
    duplicateTrashHint: "같은 내용의 파일이 이미 있어 휴지통으로",
    duplicateArchiveHint: "같은 내용의 파일이 이미 있어 보관 폴더로",
    changeFolder: "대상 폴더 변경",
    changeFolderLabel: (name: string) => `${name} 대상 폴더`,
    apply: "확인",
    moreFiles: (count: string) => `파일 ${count}개 더 보기`,
    toTrash: (count: string) => `${count}개 파일을 휴지통으로`,
    toArchive: (count: string, folder: string) =>
      `${count}개 파일을 보관 폴더(${folder})로`,
    reclaim: (size: string) => `${size} 확보 예상`,
    groupTitle: (name: string, others: string, size: string) =>
      `${name} 외 ${others}개 · 각 ${size}`,
    groupLabel: (name: string) => `${name} 그룹 정리`,
    keepLabel: (name: string) => `${name} 남기기`,
    openFile: "열기",
    revealFile: "위치 보기",
    openFileLabel: (name: string) => `${name} 열기`,
    revealFileLabel: (name: string) => `${name} 위치 보기`,
    fileUnavailable: (detail: string) => `파일을 열 수 없습니다. (${detail})`,
    keep: "남김",
    trash: "휴지통",
    archive: "보관",
    nothing: "정리할 항목이 없습니다.",
    includeDirectory: (alias: string) => `${alias} 포함`,
    moreGroups: (count: string) => `그룹 ${count}개 더 보기`,
    close: "닫기",
    execute: (count: string) => `${count}건 실행`,
    running: "정리하는 중",
    undoing: "되돌리는 중",
    finished: "정리 완료",
    stopped: "정리 중단됨",
    resultSummary: (done: string, skipped: string, failed: string) =>
      `${done}건 정리 · ${skipped}건 건너뜀 · ${failed}건 실패`,
    problems: (count: string) => `문제 ${count}건`,
    skippedLabel: "건너뜀",
    failedLabel: "실패",
    showHistory: "이력에서 보기",
    undo: "되돌리기",
    done: "완료",
    undone: (count: string) => `${count}건을 원래 위치로 되돌렸습니다.`,
    undoProblems: (count: string) => `${count}건은 되돌리지 못했습니다.`,
    trashedHint: (count: string) =>
      `휴지통으로 보낸 ${count}개는 앱에서 되돌릴 수 없습니다. 휴지통에서 직접 복원하세요.`,
    skipDirectory: {
      noPreset: "건너뜀: 프리셋 없음",
      invalidPreset:
        "건너뜀: 프리셋 설정에 잘못된 값이 있음. 프리셋을 열어 다시 저장하세요.",
      unavailable: "건너뜀: 디렉터리를 읽을 수 없음",
      noTasks: "건너뜀: 이 프리셋에서 지금 실행할 수 있는 작업이 없음",
    } satisfies Record<SkipDirectory, string>,
    skipReason: {
      missing: "스캔 이후 파일이 사라짐",
      changed: "스캔 이후 파일이 변경됨",
      keepChanged: "남기기로 한 파일이 사라지거나 변경되어 제거하지 않음",
      targetExists: "옮길 자리에 이미 다른 파일이 있음",
    } satisfies Record<SkipReason, string>,
  },
  settings: {
    title: "설정",
    runTitle: "정리 실행",
    quickRun: "빠른 실행 사용",
    quickRunHint:
      '켜면 디렉터리 목록에 "빠른 실행" 버튼이 생깁니다. 미리보기를 건너뛰고 프리셋대로 바로 정리하며, 누를 때마다 한 번 확인합니다. 휴지통으로 보낼 파일이 있거나 변경이 100건을 넘으면 미리보기에서 멈춥니다. 무엇이 바뀔지 먼저 보려면 평소처럼 정리를 쓰세요.',
    historyTitle: "실행 이력",
    retentionDays: "보존 기간",
    days: "일",
    retentionMinRuns: "최소",
    runs: "건 유지",
    retentionHint:
      "입력을 마치면 바로 저장합니다. 기간이 지난 이력은 다음 정리를 실행할 때 지워지고, 지워진 실행은 되돌릴 수 없습니다.",
    retentionRange: (
      maxDays: string,
      maxRuns: string,
      days: string,
      runs: string,
    ) =>
      `보존 기간은 1~${maxDays}일, 최소 건수는 0~${maxRuns}건이어야 합니다. 지금 저장된 값은 ${days}일, ${runs}건입니다.`,
    saved: "설정을 저장했습니다.",
    loadFailed:
      "설정을 읽지 못해 고칠 수 없습니다. 읽을 수 있게 될 때까지 실행 이력을 자동으로 지우지 않습니다.",
    clearHistory: "이력 모두 지우기",
    clearHistoryTitle: "실행 이력을 모두 지울까요?",
    clearHistoryBody:
      "지우면 지난 실행을 되돌릴 수 없습니다. 정리된 파일에는 영향이 없습니다.",
    clearHistoryConfirm: "모두 지우기",
    historyCleared: (count: string) => `실행 이력 ${count}건을 지웠습니다.`,
    historyAlreadyEmpty: "지울 실행 이력이 없습니다.",
    dataTitle: "데이터",
    dataHint: "설정·프리셋·이력은 이 컴퓨터에만 저장됩니다.",
    revealData: "데이터 폴더 열기",
    clearCache: "해시 캐시 지우기",
    cacheHint:
      "해시 캐시를 지우면 다음 중복 검사가 느려질 뿐 다른 영향은 없습니다.",
    cacheCleared: "해시 캐시를 지웠습니다.",
    aboutTitle: "정보",
    versions: (app: string, core: string) => `청소 ${app} · 코어 ${core}`,
  },
  history: {
    title: "이력",
    empty: "아직 실행한 정리가 없습니다.",
    select: "실행을 선택하세요.",
    runSummary: (directories: string, done: string) =>
      `${directories} · ${done}건`,
    undoneBadge: "되돌림",
    partlyUndoneBadge: "일부 되돌림",
    stoppedBadge: "중단됨",
    unfinishedBadge: "비정상 종료",
    undoAll: "전체 되돌리기",
    undoDirectory: (alias: string) => `${alias}만 되돌리기`,
    undoDirectoryTitle: (alias: string) =>
      `${alias}의 변경을 원래 위치로 되돌릴까요?`,
    undoTitle: (count: string) => `${count}건을 원래 위치로 되돌릴까요?`,
    actions: { move: "이동", trash: "휴지통", createDir: "폴더 생성" },
    undoneEntry: "되돌림",
    pendingEntry: "결과 확인 안 됨 (실행 도중 종료)",
    moreEntries: (count: string) => `외 ${count}건`,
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
    previewWith: "미리보기",
    previewDirectory: "미리보기에 쓸 디렉터리",
    preview: "이 설정으로 살펴보기",
    previewHint:
      "저장하지 않아도 지금 설정으로 살펴봅니다. 파일은 바꾸지 않습니다.",
    previewNoDirectory:
      "미리보기에 쓸 수 있는 디렉터리가 없습니다. 디렉터리를 먼저 등록하세요.",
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
    custom: "사용자 정의 패턴 (정규식, 한 줄에 하나)",
    customHint:
      "확장자를 뺀 이름의 끝에 맞으면 버전 표기로 봅니다. 대소문자는 가리지 않습니다. 첫 번째 괄호에 숫자가 잡히면 그 숫자가 큰 쪽을 최신본으로 보고, 없으면 수정 시각으로 정합니다. 한 이름에서 한 번만, 기본 표기보다 먼저 맞춰 봅니다. 구분 기호(_ 등)도 함께 적으세요. 예: _r(\\d+)",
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
      regex: "정규식",
    } satisfies Record<NameMatch, string>,
    regexHint:
      "확장자를 뺀 이름에 맞춥니다. 일부에만 맞아도 되고 대소문자는 가리지 않습니다. 이름 전체에 맞추려면 ^ 와 $ 를 쓰세요. 괄호나 마침표 같은 기호를 글자 그대로 찾으려면 앞에 \\ 를 붙입니다. 예: ^IMG_\\d{4}$",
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
    captured: "촬영 일시 (사진·동영상, 없으면 수정 시각)",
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
  matchesEmpty:
    "빈 글자와도 맞는 정규식은 쓸 수 없습니다. 예: x* 대신 x+ 를 쓰세요.",
  invalidPattern:
    "정규식으로 읽을 수 없습니다. 문법이 틀렸거나, 200자를 넘거나, 반복 횟수가 너무 크거나, 역참조(\\1)·전후방 탐색((?=…))처럼 지원하지 않는 문법이 들어 있을 수 있습니다.",
};

/** `classify.rules[2].target` 같은 필드 경로를 사람이 읽을 위치로 바꾼다. */
export function describeField(field: string): string {
  const index = /\[(\d+)\]/.exec(field)?.[1];
  const position = index === undefined ? "" : ` ${Number(index) + 1}번`;
  if (field === "name") return ko.presets.name;
  if (field.startsWith("dedupe"))
    return `${ko.dedupe.title} › ${ko.dedupe.archiveFolder}`;
  if (field.startsWith("versions.markers.custom"))
    return `${ko.versions.title} › 사용자 정의 패턴${position}(빈 줄은 세지 않음)`;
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
    case "planNotFound":
      return "정리 계획을 찾을 수 없습니다. 다시 살펴봐 주세요.";
    case "runNotFound":
      return "실행 이력을 찾을 수 없습니다.";
    case "invalidEdit":
      return "적용할 수 없는 변경입니다. 그룹마다 파일을 하나 이상 남겨야 하고, 대상 폴더는 디렉터리 안의 상대 경로여야 합니다.";
    case "busy":
      return "다른 정리 작업이 진행 중입니다.";
    case "cancelled":
      return "취소했습니다.";
    case "presetNotFound":
      return "프리셋을 찾을 수 없습니다.";
    case "builtInReadOnly":
      return ko.presets.builtInHint;
    case "invalidAlias":
      return "표시 이름을 입력하세요.";
    case "invalidPreset":
      return `${describeField(e.field)}: ${invalidReason[e.reason]}`;
    case "invalidSettings":
      return "설정 값이 허용 범위를 벗어났습니다.";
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
