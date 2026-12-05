// 코어 커맨드 호출. 컴포넌트는 invoke를 직접 부르지 않고 이 모듈만 쓴다.

import { Channel, invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type {
  Directory,
  DirectoryEdit,
  DirectoryStats,
  DirectoryView,
  JournalEntry,
  Listing,
  Plan,
  PlanEdit,
  Preset,
  PresetDefaults,
  Progress,
  Run,
  RunReport,
  Settings,
  UndoReport,
} from "./types";

export * from "./types";

export const coreVersion = () => invoke<string>("core_version");

export const listDirectories = () => invoke<DirectoryView[]>("directory_list");

export const suggestDirectories = () =>
  invoke<string[]>("directory_suggestions");

/** 폴더 선택 대화상자를 연다. 취소하면 null. */
export const pickDirectory = () => invoke<string | null>("directory_pick");

export const addDirectory = (path: string, allowOverlap: boolean) =>
  invoke<Directory>("directory_add", { path, allowOverlap });

export const updateDirectory = (id: string, edit: DirectoryEdit) =>
  invoke<Directory>("directory_update", { id, edit });

export const removeDirectory = (id: string) =>
  invoke<void>("directory_remove", { id });

export const directoryStats = (id: string) =>
  invoke<DirectoryStats>("directory_stats", { id });

export const revealDirectory = (id: string) =>
  invoke<void>("directory_reveal", { id });

/** 등록된 디렉터리 안의 폴더 하나를 읽는다. location은 디렉터리 기준 경로 조각. */
export const browse = (id: string, location: string[]) =>
  invoke<Listing>("browse_list", { id, location });

export const openEntry = (id: string, location: string[]) =>
  invoke<void>("browse_open", { id, location });

export const revealEntry = (id: string, location: string[]) =>
  invoke<void>("browse_reveal", { id, location });

/** 미리보기에 나온 파일을 OS 기본 프로그램으로 연다. 등록된 디렉터리 안의 파일만 받는다. */
export const openFile = (path: string) => invoke<void>("file_open", { path });

/** 미리보기에 나온 파일을 OS 파일 탐색기에서 보여준다. */
export const revealFile = (path: string) =>
  invoke<void>("file_reveal", { path });

/** 진행 상황을 받을 채널을 만든다. */
function progressChannel(onProgress: (progress: Progress) => void) {
  const channel = new Channel<Progress>();
  channel.onmessage = onProgress;
  return channel;
}

/** 디렉터리들을 스캔해 변경 계획을 만든다. 파일을 변경하지 않는다. */
export const createPlan = (
  ids: string[],
  onProgress: (progress: Progress) => void,
) =>
  invoke<Plan>("plan_create", { ids, onProgress: progressChannel(onProgress) });

/**
 * 저장하지 않은 프리셋으로 디렉터리 하나를 살펴본다. 파일을 변경하지 않고, 돌려받은 계획은
 * 고치거나 실행할 수 없다.
 */
export const previewPreset = (
  directoryId: string,
  preset: Preset,
  onProgress: (progress: Progress) => void,
) =>
  invoke<Plan>("preset_preview", {
    directoryId,
    preset,
    onProgress: progressChannel(onProgress),
  });

/** 미리보기에서의 편집을 반영하고 바뀐 계획을 받는다. */
export const updatePlan = (planId: string, edit: PlanEdit) =>
  invoke<Plan>("plan_update", { planId, edit });

export const discardPlan = (planId: string) =>
  invoke<void>("plan_discard", { planId });

export const executePlan = (
  planId: string,
  onProgress: (progress: Progress) => void,
) =>
  invoke<RunReport>("plan_execute", {
    planId,
    onProgress: progressChannel(onProgress),
  });

/** 진행 중인 스캔·실행·되돌리기를 취소한다. */
export const cancelJob = () => invoke<void>("job_cancel");

export const listHistory = () => invoke<Run[]>("history_list");

export const historyEntries = (runId: string) =>
  invoke<JournalEntry[]>("history_entries", { runId });

/** 실행을 되돌린다. directoryId가 있으면 그 디렉터리만. */
export const undoRun = (
  runId: string,
  directoryId: string | null,
  onProgress: (progress: Progress) => void,
) =>
  invoke<UndoReport>("history_undo", {
    runId,
    directoryId,
    onProgress: progressChannel(onProgress),
  });

/** 계획의 디렉터리들 사이에서 중복을 찾아 계획에 더한다. 파일을 변경하지 않는다. */
export const findCrossDuplicates = (
  planId: string,
  onProgress: (progress: Progress) => void,
) =>
  invoke<Plan>("plan_cross", {
    planId,
    onProgress: progressChannel(onProgress),
  });

/** 디렉터리 하나를 이번 실행에 한해 다른 프리셋으로 다시 살펴본다. 연결은 바뀌지 않는다. */
export const swapPlanPreset = (
  planId: string,
  directoryId: string,
  presetId: string,
  onProgress: (progress: Progress) => void,
) =>
  invoke<Plan>("plan_preset", {
    planId,
    directoryId,
    presetId,
    onProgress: progressChannel(onProgress),
  });

/** 저장 위치를 묻고 리포트를 저장한다. 취소하면 false. */
export const saveReport = (fileName: string, contents: string) =>
  invoke<boolean>("report_save", { fileName, contents });

export const listPresets = () => invoke<Preset[]>("preset_list");

export const presetDefaults = () => invoke<PresetDefaults>("preset_defaults");

export const savePreset = (preset: Preset) =>
  invoke<Preset>("preset_save", { preset });

export const duplicatePreset = (id: string, name: string) =>
  invoke<Preset>("preset_duplicate", { id, name });

/** 프리셋을 삭제하고 연결이 끊긴 디렉터리 ID를 돌려준다. */
export const deletePreset = (id: string) =>
  invoke<string[]>("preset_delete", { id });

/** 저장 위치를 묻고 내보낸다. 취소하면 false. */
export const exportPreset = (id: string, fileName: string) =>
  invoke<boolean>("preset_export", { id, fileName });

/** 파일을 고르게 해 가져온다. 취소하면 null. */
export const importPreset = () => invoke<Preset | null>("preset_import");

/** 창에 끌어다 놓은 경로를 받는다. 구독을 끊는 함수를 돌려준다. */
export function onPathsDropped(handler: (paths: string[]) => void): () => void {
  let unlisten: (() => void) | undefined;
  let cancelled = false;
  getCurrentWebview()
    .onDragDropEvent((event) => {
      if (event.payload.type === "drop") handler(event.payload.paths);
    })
    .then((stop) => {
      if (cancelled) stop();
      else unlisten = stop;
    })
    .catch((error: unknown) => {
      console.error("drag-drop listener failed", error);
    });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}

export const appVersion = () => invoke<string>("app_version");

export const getSettings = () => invoke<Settings>("settings_get");

/** 설정을 저장한다. 범위를 벗어나면 `invalidSettings`로 거부한다. */
export const saveSettings = (settings: Settings) =>
  invoke<Settings>("settings_save", { settings });

/** 실행 이력을 모두 지우고 지운 건수를 돌려준다. */
export const clearHistory = () => invoke<number>("history_clear");

export const clearHashCache = () => invoke<void>("cache_clear");

export const revealData = () => invoke<void>("data_reveal");
