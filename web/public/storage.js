// A tool keeps what its viewer chose (a split, a translation shown, the sizes of its panels) in
// localStorage, under its own origin. In labdeck's frame that origin is not always kept: Safari
// keeps little of what a page of another site stores in a frame, and a tool started again may
// get another port, and with it another origin. So labdeck keeps the tool's localStorage for it.
// The relay puts this in the tool's page before the tool's own scripts, with what labdeck kept
// for that tool written in front of it as __labdeckKept: that is put back first, and every
// change the page makes after is sent to labdeck.
(function () {
  var kept = self.__labdeckKept || {};
  delete self.__labdeckKept;
  var store;
  try {
    store = window.localStorage;
    if (!store) return;
  } catch (e) {
    return;
  }
  var proto = Storage.prototype;
  var setItem = proto.setItem;
  var removeItem = proto.removeItem;
  var clear = proto.clear;
  var key;
  for (key in kept) {
    try {
      setItem.call(store, key, kept[key]);
    } catch (e) {
      // Full or refused: the page goes on with its defaults.
    }
  }

  var changed = {};
  var any = false;
  var timer = 0;
  var send = function (leaving) {
    clearTimeout(timer);
    if (!any) return;
    var body = JSON.stringify(changed);
    changed = {};
    any = false;
    fetch("/__labdeck/storage", { method: "POST", headers: { "content-type": "application/json" }, body: body, keepalive: leaving === true, credentials: "same-origin" }).catch(function () {});
  };
  var note = function (name, value) {
    changed[String(name)] = value === null ? null : String(value);
    any = true;
    clearTimeout(timer);
    timer = setTimeout(send, 300);
  };
  // What this origin already had and labdeck did not, from before labdeck kept it.
  for (var i = 0; i < store.length; i++) {
    key = store.key(i);
    if (key !== null && !Object.prototype.hasOwnProperty.call(kept, key)) note(key, store.getItem(key));
  }

  proto.setItem = function (name, value) {
    setItem.call(this, name, value);
    if (this === store) note(name, value);
  };
  proto.removeItem = function (name) {
    removeItem.call(this, name);
    if (this === store) note(name, null);
  };
  proto.clear = function () {
    if (this === store) for (var j = 0; j < store.length; j++) note(store.key(j), null);
    clear.call(this);
  };
  window.addEventListener("pagehide", function () {
    send(true);
  });
})();
