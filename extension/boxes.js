// Boxes that lie over a page and are not what they say: "Click Allow if you are not a
// robot", false notifications, see-through sheets that catch every click, "press Win + R".
// This only judges what shield-page.js has seen, so that it can be tested without a browser
// (boxes.test.mjs). What a person may want to answer always stays: real captchas, sign-ins,
// questions about cookies, and words of the site itself.
(() => {
  /** No real captcha asks for any of this. */
  const LURE = new RegExp(
    [
      "(click|press|tap|hit|push|choose)[^.]{0,25}[\"'“”«»]?\\ballow\\b",
      "\\ballow\\b[^.]{0,40}(robot|human|continue|watch|download|access|verif)",
      "win(dows)?(\\s+key)?\\s*\\+\\s*[rx]\\b",
      "ctrl\\s*\\+\\s*v\\b",
      "(open|start|launch)[^.]{0,20}(powershell|terminal|command prompt)",
      "(your|this) (computer|pc|device|system|browser) (is|may be|has been|was) (infected|at risk|damaged|blocked|outdated)",
      "\\d+ (virus|threat)",
      "you('ve| have) (won|been (selected|chosen))",
      "(اضغط|انقر)[^.]{0,30}(سماح|السماح)",
      "(جهازك|حاسوبك|متصفحك)[^.]{0,20}(مصاب|في خطر)",
      "لقد (ربحت|فزت)",
    ].join("|"),
    "i",
  );
  const COOKIES = /cookies?\b|consent|gdpr|ملفات تعريف/i;
  /** A question or a word of the site. It is not for us to take that away. */
  const STAYS =
    /privacy|ad.?block|adblocker|subscri|sign.?(in|up)|log.?in|password|paywall|your age|years old|الخصوصية|مانع الإعلانات|تسجيل الدخول|اشترك|كلمة المرور/i;

  /**
   * box: { fixed, layer, late, outside, frame, shut, share, text, name, fields, keeps, covers }
   *   layer: its z-index    late: it came after the page was there
   *   outside: it was put beside the page, not into it
   *   frame: "empty" (written by a script), "foreign" (another site), "own" or ""
   *   shut: nothing can be found in it, although something is there
   *   share: how much of the window it takes, 0 to 1
   *   text, name: what can be read in it, and what it is called
   *   fields: places to type    keeps: a real captcha, or the real button, is in it
   *   covers: it lies over what the person has to press
   *   asked: it came right after a click of the person, and nobody is led here
   */
  function isFake(box) {
    if (box.keeps || box.fields > 0) return false;
    const over = box.fixed || box.covers;
    if (!over) return false;
    // "Allow all cookies and continue" has the words of a lure, and is none.
    if (COOKIES.test(`${box.text ?? ""} ${box.name ?? ""}`)) return false;
    if (LURE.test(box.text ?? "")) return true;
    if (STAYS.test(`${box.text ?? ""} ${box.name ?? ""}`)) return false;
    if (!box.late || box.asked) return false;
    const odd = [box.outside, box.layer >= 2_147_000_000, box.frame === "empty" || box.frame === "foreign", box.shut].filter(Boolean).length;
    return odd >= (box.covers ? 1 : 2);
  }
  globalThis.thrustBoxes = { isFake };
})();
