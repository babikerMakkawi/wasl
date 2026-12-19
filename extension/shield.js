// The ad shield, inside the page itself: pop-ups that nobody asked for do not
// open. Only on sites where the person switched it on, and while Thrust leads somebody
// through pages that make people wait. Then it is strict: no new window at all.
// There are three ways to open one: window.open, a click made by a script, and a form
// sent by a script. Each of them can also be borrowed from an empty frame.
(() => {
  const MARK = Symbol.for("thrust-shield");
  if (window[MARK]) return;

  const clock = performance.now.bind(performance);
  const site = (h) => h.split(".").slice(-2).join(".");
  const own = site(location.hostname || "x");
  let strict = false;
  let swapped = -Infinity; // when the page last wanted to open itself once more
  let allowed = "";
  const parse = (url) => {
    try {
      return new URL(url || "about:blank", document.baseURI);
    } catch {
      return null;
    }
  };
  /** Somewhere else on the web? Pop-ups of the site itself are left alone. */
  const away = (url) => {
    const u = parse(url);
    return strict || !u || !/^https?:$/.test(u.protocol) || site(u.hostname) !== own;
  };
  const tell = (url) => {
    const u = parse(url);
    if (u && u.hostname === location.hostname && u.pathname === location.pathname) swapped = clock();
    document.dispatchEvent(new CustomEvent("thrust-popup", { detail: u?.href ?? "" }));
  };

  // Pages check whether their pop-up is there; this one looks alive.
  const decoy = () => {
    const w = { closed: false, opener: null, focus() {}, blur() {}, postMessage() {}, moveTo() {}, resizeTo() {} };
    w.close = () => (w.closed = true);
    w.location = { href: "about:blank", assign() {}, replace() {} };
    w.document = { write() {}, writeln() {}, open() {}, close() {}, body: null };
    return w;
  };
  const opens = (target) => target && !/^_(self|parent|top)$/i.test(target);
  const stops = (a) => a?.tagName === "A" && opens(a.target) && away(a.href);

  function guard(win) {
    if (win[MARK]) return;
    Object.defineProperty(win, MARK, { value: true });
    const open = win.open;
    win.open = function (url, ...rest) {
      if (!away(url)) return open.call(this, url, ...rest);
      tell(url);
      return decoy();
    };
    const click = win.HTMLElement.prototype.click;
    win.HTMLElement.prototype.click = function () {
      if (stops(this)) return tell(this.href);
      return click.call(this);
    };
    const dispatch = win.EventTarget.prototype.dispatchEvent;
    win.EventTarget.prototype.dispatchEvent = function (e) {
      if (e?.type === "click" && !e.isTrusted && stops(this)) {
        tell(this.href);
        return false;
      }
      return dispatch.call(this, e);
    };
    for (const name of ["submit", "requestSubmit"]) {
      const send = win.HTMLFormElement.prototype[name];
      win.HTMLFormElement.prototype[name] = function (...a) {
        if (opens(this.target) && away(this.action)) return tell(this.action);
        return send.apply(this, a);
      };
    }
    // An empty frame has all of these fresh. It gets ours in the moment it is looked into.
    for (const [name, inside] of [["contentWindow", (w) => w], ["contentDocument", (d) => d?.defaultView]]) {
      const old = Object.getOwnPropertyDescriptor(win.HTMLIFrameElement.prototype, name);
      Object.defineProperty(win.HTMLIFrameElement.prototype, name, {
        ...old,
        get() {
          const it = old.get.call(this);
          try {
            const w = inside(it);
            if (w?.document) guard(w);
          } catch {
            // It belongs to another site, and has nothing that could be borrowed.
          }
          return it;
        },
      });
    }
  }
  guard(window);

  // "Click Allow if you are not a robot": spam for ever after. Not while we lead.
  const asks = window.Notification?.requestPermission;
  if (asks)
    window.Notification.requestPermission = function (f, ...rest) {
      if (!strict) return asks.call(this, f, ...rest);
      f?.("denied");
      return Promise.resolve("denied");
    };

  // "Press Win + R, then Ctrl + V": the page has put a harmful command into the clipboard.
  // While we lead, nothing gets in there but what the person copies.
  const paper = window.Clipboard?.prototype;
  for (const name of ["writeText", "write"]) {
    const put = paper?.[name];
    if (!put) continue;
    paper[name] = function (...a) {
      return strict ? Promise.reject(new DOMException("Write permission denied.", "NotAllowedError")) : put.apply(this, a);
    };
  }
  const command = Document.prototype.execCommand;
  Document.prototype.execCommand = function (name, ...a) {
    if (strict && /^(copy|cut)$/i.test(name)) return false;
    return command.call(this, name, ...a);
  };
  // A copied text that is not what was marked, and full screen. Nothing about "Leave this
  // site?": a tab that listens for that cannot be closed any more once it is frozen.
  for (const type of ["copy", "cut"])
    window.addEventListener(type, (e) => strict && e.stopImmediatePropagation(), true);
  const full = Element.prototype.requestFullscreen;
  if (full)
    Element.prototype.requestFullscreen = function (...a) {
      return strict ? Promise.reject(new TypeError("Permissions check failed")) : full.apply(this, a);
    };

  // "The page opens once more in a new tab, and this one becomes the ad."
  window.navigation?.addEventListener("navigate", (e) => {
    const to = e.destination.url;
    if (!strict || !e.cancelable || e.userInitiated || to === allowed || clock() - swapped > 3000) return;
    if (!away(to) || site(parse(to)?.hostname ?? "") === own) return;
    e.preventDefault();
    tell(to);
  });

  document.addEventListener("thrust-strict", (e) => (strict = e.detail === "on"));
  document.addEventListener("thrust-go", (e) => (allowed = String(e.detail)));
})();
