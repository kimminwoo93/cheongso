import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

type CoreStatus =
  | { state: "loading" }
  | { state: "ready"; version: string }
  | { state: "error"; message: string };

function App() {
  const [core, setCore] = useState<CoreStatus>({ state: "loading" });

  useEffect(() => {
    invoke<string>("core_version")
      .then((version) => setCore({ state: "ready", version }))
      .catch((error: unknown) =>
        setCore({ state: "error", message: String(error) }),
      );
  }, []);

  return (
    <main>
      <h1>청소</h1>
      <p>디렉터리에 놓인 파일을 자동으로 정리합니다.</p>
      {core.state === "loading" && <p>코어 확인 중…</p>}
      {core.state === "ready" && <p>코어 버전 {core.version}</p>}
      {core.state === "error" && (
        <p role="alert">코어 호출 실패: {core.message}</p>
      )}
    </main>
  );
}

export default App;
