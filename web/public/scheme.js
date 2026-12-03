// labdeck shows a tool's page in a frame, and Safari does not tell a frame the system's colour
// scheme: there (prefers-color-scheme: dark) stays false on a dark Mac, and a page that follows
// the system turns light. The relay puts this first in the tool's page. labdeck tells it its
// own scheme, by the frame's name when the page starts and by a message when the scheme
// changes, and the page's question for the colour scheme is answered with labdeck's, and told
// when it changes. Outside labdeck's frame it does nothing.
(function () {
  var told = /^labdeck-(dark|light)$/.exec(window.name);
  if (!told || window.parent === window) return;
  var dark = told[1] === "dark";
  var real = window.matchMedia.bind(window);
  var lists = [];
  var asked = function (query) {
    var found = /^\s*\(\s*prefers-color-scheme\s*:\s*(dark|light)\s*\)\s*$/i.exec(String(query));
    return found && found[1].toLowerCase();
  };
  window.matchMedia = function (query) {
    var scheme = asked(query);
    if (!scheme) return real(query);
    var list = new EventTarget();
    Object.defineProperty(list, "media", { value: String(query) });
    Object.defineProperty(list, "matches", { get: function () { return (scheme === "dark") === dark; } });
    list.onchange = null;
    list.addListener = function (listener) { list.addEventListener("change", listener); };
    list.removeListener = function (listener) { list.removeEventListener("change", listener); };
    lists.push(list);
    return list;
  };
  window.addEventListener("message", function (event) {
    if (event.source !== window.parent || !event.data || event.data.type !== "labdeck-scheme") return;
    var now = event.data.dark === true;
    if (now === dark) return;
    dark = now;
    lists.forEach(function (list) {
      var change = new Event("change");
      change.matches = list.matches;
      change.media = list.media;
      list.dispatchEvent(change);
      if (typeof list.onchange === "function") list.onchange(change);
    });
  });
})();
