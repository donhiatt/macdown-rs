// Injected into every preview page. Reports layout and text counts to the app.
(function () {
  if (window.__md) return;
  var pending = false;

  function words(s) {
    if (window.Intl && Intl.Segmenter) {
      var n = 0, it = new Intl.Segmenter(undefined, { granularity: 'word' }).segment(s);
      for (var x of it) if (x.isWordLike) n++;
      return n;
    }
    var m = s.match(/[\p{L}\p{N}]+/gu);
    return m ? m.length : 0;
  }

  // Port of MPGetNodeTextCount (DOMNode+Text.m).
  function count(node, acc) {
    if (node.nodeType === 1) {
      var tag = node.tagName.toUpperCase();
      if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'HEAD') return;
      if (tag === 'CODE') {
        var inner = { w: 0, c: 0, n: 0 };
        for (var k = node.firstChild; k; k = k.nextSibling) count(k, inner);
        acc.c += inner.c; acc.n += inner.n;
        var pre = node.parentElement && node.parentElement.tagName.toUpperCase() === 'PRE';
        if (!pre && inner.w) acc.w += 1;
        return;
      }
      for (var c = node.firstChild; c; c = c.nextSibling) count(c, acc);
    } else if (node.nodeType === 3 || node.nodeType === 4) {
      var s = node.nodeValue || '';
      acc.w += words(s);
      acc.c += s.replace(new RegExp('[\\n\\r\\u2028\\u2029\\u0085]', 'g'), '').length;
      acc.n += s.replace(/\s/g, '').length;
    }
  }

  function send() {
    pending = false;
    if (!document.body || !window.ipc) return;
    var de = document.documentElement;
    var hs = Array.prototype.map.call(
      document.querySelectorAll('h1, h2, h3, h4, h5, h6, img:only-child'),
      function (n) { return n.getBoundingClientRect().top + window.scrollY; });
    var acc = { w: 0, c: 0, n: 0 };
    count(document.body, acc);
    window.ipc.postMessage(JSON.stringify({
      headers: hs,
      content_height: Math.max(de.scrollHeight, document.body.scrollHeight),
      visible_height: window.innerHeight,
      words: acc.w, characters: acc.c, characters_no_spaces: acc.n
    }));
  }

  window.__md = {
    report: function () {
      if (pending) return;
      pending = true;
      // Not requestAnimationFrame: it is suspended while the window is hidden
      // or occluded, which would starve the app of reports.
      setTimeout(send, 30);
    },
    scrollTo: function (y) { window.scrollTo(0, y); }
  };

  document.addEventListener('DOMContentLoaded', window.__md.report);
  window.addEventListener('load', window.__md.report);
  window.addEventListener('resize', window.__md.report);
  document.addEventListener('DOMContentLoaded', function () {
    if (window.ResizeObserver) new ResizeObserver(window.__md.report).observe(document.documentElement);
  });
})();
