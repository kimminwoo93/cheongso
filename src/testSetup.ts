// 화면 테스트는 한국어 문구로 확인한다. 테스트마다 한국어에서 시작한다.
// 영어는 `i18n/index.test.ts`가 따로 확인한다.

import { beforeEach } from "vitest";
import { setLanguage } from "./i18n";

beforeEach(() => setLanguage("ko"));
