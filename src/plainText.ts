/**
 * 글자를 적는 입력란에 붙이는 속성.
 *
 * 이 앱의 입력란은 폴더 이름·확장자·패턴처럼 적은 그대로 쓰여야 하는 값이다.
 * 운영체제의 자동 수정과 자동 대문자가 켜져 있으면 `mp4`가 `Mp4`로 바뀌고,
 * 바뀐 글자를 확정하느라 그 다음 첫 클릭이 버튼에 닿지 않는다.
 */
export const plainText = {
  autoCorrect: "off",
  autoCapitalize: "off",
  autoComplete: "off",
  spellCheck: false,
} as const;
