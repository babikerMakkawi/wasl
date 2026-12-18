// Finds lists of films (DASH) inside other data: many large sites write them into
// their pages, as text within text. Beside the list there is often an ordinary
// file of the same film. Gives [{ list, files }]. No browser calls, so Node can
// test it.
globalThis.thrustLists = (text) => {
  const BEGIN = /(?:<|\\+u003[cC])MPD[\s\\]/g;
  const END = /(?:<|\\+u003[cC])\\*\/MPD(?:>|\\+u003[eE])/;
  const LONGEST = 500_000;
  const BESIDE = 8_000;
  const found = new Map();
  /** Addresses of files in a stretch of text, whatever its escapes. */
  const files = (s) => {
    const all = new Set();
    for (let [u] of s.matchAll(/https?:(?:\\*\/){2}[^"'\s<>]{10,4000}/g)) {
      u = u.replace(/\\+$/, "");
      for (let i = 0; i < 5 && u.includes("\\"); i++) {
        try {
          u = JSON.parse(`"${u}"`);
        } catch {
          break;
        }
      }
      if (/^https?:\/\/[^/\\]+\/[^?\\]*\.mp4(\?|$)/.test(u)) all.add(u);
    }
    return [...all].slice(0, 8);
  };
  if (typeof text !== "string" || text.length > 12_000_000) return [];
  let tried = 0;
  for (const m of text.matchAll(BEGIN)) {
    if (found.size >= 40 || ++tried > 200) break;
    let s = text.slice(m.index, m.index + LONGEST);
    const end = END.exec(s);
    if (!end) break; // no other one can have an end either
    s = s.slice(0, end.index + end[0].length);
    const after = m.index + s.length;
    const beside = text.slice(Math.max(0, m.index - BESIDE), m.index) + " " + text.slice(after, after + BESIDE);
    // Every layer of text in text has its own escapes.
    for (let i = 0; i < 5 && !/^<MPD\s[^<]*="/.test(s); i++) {
      try {
        s = JSON.parse(`"${s}"`);
      } catch {
        break;
      }
    }
    if (/^<MPD\s[^<]*="/.test(s) && s.endsWith("</MPD>")) found.set(s, files(beside));
  }
  return [...found].map(([list, files]) => ({ list, files }));
};
