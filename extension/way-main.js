// Inside pages that make people wait, before their own scripts: a clock that can go
// faster. It runs at normal speed until way-page.js says otherwise, which it does only
// while a countdown is really running. Servers that look at their own clock are not
// fooled by this; there the page is opened again and the time is really waited.
(() => {
  const MARK = Symbol.for("thrust-way");
  if (window[MARK]) return;
  Object.defineProperty(window, MARK, { value: true });

  const later = window.setTimeout;
  const noLater = window.clearTimeout;
  const OldDate = Date;
  const now = performance.now.bind(performance);
  let speed = 1;
  let ahead = 0; // how much the page's clock is before the real one
  let last = now();
  const clock = () => {
    const n = now();
    ahead += (n - last) * (speed - 1);
    last = n;
    return n + ahead;
  };

  // ---- timers. Short ones are for movement on the page and stay as they are.
  const mine = new Map();
  let next = 0; // the browser's timer for the first of ours
  const plan = () => {
    noLater(next);
    next = 0;
    if (!mine.size) return;
    let due = Infinity;
    for (const t of mine.values()) due = Math.min(due, t.due);
    next = later(run, Math.max(4, (due - clock()) / speed));
  };
  const run = () => {
    const at = clock();
    for (const [id, t] of [...mine]) {
      if (t.due > at + 1 || !mine.has(id)) continue;
      t.every ? (t.due = at + t.every) : mine.delete(id);
      try {
        t.f.apply(window, t.args);
      } catch (e) {
        later(() => {
          throw e;
        }); // as if the browser had called it
      }
    }
    plan();
  };
  const add = (f, ms, args, again) => {
    // A number of the browser's own. Pages stop all timers by counting up to the last
    // one, so a number of our own choice could keep them counting for minutes.
    const id = later(() => {}, 0);
    mine.set(id, { f, args, due: clock() + ms, every: again ? ms : 0 });
    plan();
    return id;
  };
  const every = window.setInterval;
  window.setTimeout = function setTimeout(f, ms, ...a) {
    return typeof f === "function" && ms >= 300 ? add(f, Number(ms), a, false) : later(f, ms, ...a);
  };
  window.setInterval = function setInterval(f, ms, ...a) {
    return typeof f === "function" && ms >= 300 ? add(f, Number(ms), a, true) : every(f, ms, ...a);
  };
  window.clearTimeout = window.clearInterval = function clearTimeout(id) {
    mine.delete(id) ? plan() : noLater(id);
  };

  // ---- the time of day, as the page sees it. Only for a countdown that does not get
  // faster without it: some ad scripts look whether the date was touched, and then keep
  // the tab busy until the memory is full.
  let touched = false;
  function touch() {
    if (touched) return;
    touched = true;
    const today = () => Math.floor(OldDate.now() + (clock() - last));
    window.Date = new Proxy(OldDate, {
      construct: (D, a, as) => Reflect.construct(D, a.length ? a : [today()], as === window.Date ? D : as),
      apply: () => new OldDate(today()).toString(),
      get: (D, k) => (k === "now" ? today : Reflect.get(D, k)),
    });
    performance.now = () => clock();
  }

  // ---- "the countdown stops while you look elsewhere"
  for (const [k, v] of [["hidden", false], ["visibilityState", "visible"], ["webkitHidden", false]])
    Object.defineProperty(document, k, { get: () => v, configurable: true });
  document.hasFocus = () => true;
  for (const where of [window, document])
    for (const type of ["visibilitychange", "webkitvisibilitychange", "blur", "pagehide"])
      where.addEventListener(
        type,
        (e) => {
          if (e.target === window || e.target === document) e.stopImmediatePropagation();
        },
        true,
      );

  // "Are you there?" The answer is that the question does not go through.
  document.addEventListener("thrust-way-ask", (e) => e.preventDefault());
  document.addEventListener("thrust-date", touch);
  document.addEventListener("thrust-speed", (e) => {
    const to = Math.min(30, Math.max(1, Number(e.detail) || 1));
    if (to === speed) return;
    clock();
    speed = to;
    plan();
  });
})();
