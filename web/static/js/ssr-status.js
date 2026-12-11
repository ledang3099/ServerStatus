// Added in this fork: load / empty / unreachable indicator for the default theme.
(function () {
  var bar = document.createElement('div');
  bar.id = 'ssr-status';
  bar.className = 'ssr-status';
  bar.textContent = '正在加载节点数据…';
  document.addEventListener('DOMContentLoaded', function () { document.body.appendChild(bar); });
  var failed = 0;
  function show(text, cls) {
    bar.textContent = text;
    bar.className = 'ssr-status ' + (cls || '');
    bar.style.display = text ? 'block' : 'none';
  }
  function poll() {
    fetch('json/stats.json', { cache: 'no-store' })
      .then(function (r) { if (!r.ok) throw new Error(r.status); return r.json(); })
      .then(function (d) {
        failed = 0;
        if (!d.servers || d.servers.length === 0) show('暂无节点：还没有服务器上报数据', 'empty');
        else show('');
      })
      .catch(function () {
        failed += 1;
        if (failed >= 2) show('服务暂时不可达，页面显示的是最后一次获取的数据，正在重试…', 'down');
      });
  }
  poll();
  setInterval(poll, 3000);
})();
