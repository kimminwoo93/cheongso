// 코어 커맨드 호출. 컴포넌트는 invoke를 직접 부르지 않고 이 모듈만 쓴다.

import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type {
  Directory,
  DirectoryEdit,
  DirectoryStats,
  DirectoryView,
  Listing,
  Preset,
  PresetDefaults,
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
