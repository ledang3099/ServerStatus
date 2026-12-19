// ServerStatus admin UI (no external dependencies; CSP: script/style from self only).
(() => {
  'use strict';
  const S = window.SSR_SCHEMA;
  let csrf = null;
  let me = null;
  let refreshTimer = null;

  // ------------------------------------------------------------------ helpers
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
  function h(tag, attrs, ...kids) {
    const el = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs || {})) {
      if (v === undefined || v === null || v === false) continue;
      if (k === 'class') el.className = v;
      else if (k === 'text') el.textContent = v;
      else if (k === 'html') el.innerHTML = v;
      else if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
      else if (k === 'value') el.value = v;
      else if (k === 'checked') el.checked = !!v;
      else el.setAttribute(k, v === true ? '' : v);
    }
    for (const kid of kids.flat()) {
      if (kid === null || kid === undefined || kid === false) continue;
      el.append(kid instanceof Node ? kid : document.createTextNode(String(kid)));
    }
    return el;
  }
  const clone = (v) => (v === undefined ? undefined : JSON.parse(JSON.stringify(v)));
  const eq = (a, b) => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);
  function getPath(obj, path) {
    let cur = obj;
    for (const p of path) {
      if (cur === null || cur === undefined) return undefined;
      cur = cur[p];
    }
    return cur;
  }
  function setPath(obj, path, v) {
    let cur = obj;
    path.slice(0, -1).forEach((p) => {
      if (typeof cur[p] !== 'object' || cur[p] === null) cur[p] = {};
      cur = cur[p];
    });
    cur[path[path.length - 1]] = v;
  }
  const isSecret = (v) => v && typeof v === 'object' && v.__secret;
  function ago(ts, now) {
    if (!ts) return '—';
    const d = Math.max(0, (now || Date.now() / 1000) - ts);
    if (d < 60) return `${Math.floor(d)} 秒前`;
    if (d < 3600) return `${Math.floor(d / 60)} 分钟前`;
    if (d < 86400) return `${Math.floor(d / 3600)} 小时前`;
    return `${Math.floor(d / 86400)} 天前`;
  }
  const fmtTime = (ts) => (ts ? new Date(ts * 1000).toLocaleString() : '—');
  function bytes(kib) {
    if (!kib && kib !== 0) return '—';
    const u = ['K', 'M', 'G', 'T'];
    let v = kib;
    let i = 0;
    while (v >= 1024 && i < u.length - 1) { v /= 1024; i++; }
    return v.toFixed(v < 10 ? 1 : 0) + u[i];
  }

  function toast(msg, bad) {
    const t = document.getElementById('toast');
    t.textContent = msg;
    t.className = 'toast' + (bad ? ' bad' : '');
    clearTimeout(t._timer);
    t._timer = setTimeout(() => t.classList.add('hidden'), bad ? 7000 : 3000);
  }

  function modal(title, body, buttons) {
    const m = document.getElementById('modal');
    m.innerHTML = '';
    const close = () => { m.classList.add('hidden'); m.innerHTML = ''; };
    const acts = h('div', { class: 'actions' });
    for (const b of buttons) {
      acts.append(h('button', { class: 'btn ' + (b.cls || ''), type: 'button', onclick: async () => {
        if (b.onClick) {
          const keep = await b.onClick();
          if (keep === false) return;
        }
        close();
      } }, b.label));
    }
    m.append(h('div', { class: 'dlg' }, h('h2', { text: title }), body, acts));
    m.classList.remove('hidden');
    m.onclick = (e) => { if (e.target === m) close(); };
    const first = m.querySelector('input,textarea,select');
    if (first) first.focus();
    return close;
  }
  const confirmBox = (title, text, okLabel, danger) => new Promise((resolve) => {
    modal(title, h('p', { text }), [
      { label: '取消', onClick: () => resolve(false) },
      { label: okLabel || '确定', cls: danger ? 'danger' : 'primary', onClick: () => resolve(true) },
    ]);
  });

  async function copyText(text) {
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      const ta = h('textarea', { value: text });
      document.body.append(ta);
      ta.select();
      document.execCommand('copy');
      ta.remove();
    }
    toast('已复制到剪贴板');
  }

  class ApiError extends Error {}
  async function api(method, path, body) {
    const opt = { method, headers: {}, credentials: 'same-origin' };
    if (body !== undefined) {
      opt.headers['Content-Type'] = 'application/json';
      opt.body = JSON.stringify(body);
    }
    if (method !== 'GET' && csrf) opt.headers['X-CSRF-Token'] = csrf;
    let r;
    try {
      r = await fetch('/admin/api/' + path, opt);
    } catch (e) {
      throw Object.assign(new ApiError('无法连接服务端：' + e.message), { status: 0 });
    }
    let data = null;
    try { data = await r.json(); } catch { /* empty body */ }
    if (r.status === 401 && path !== 'login') {
      const first = !csrf && path === 'session';
      csrf = null;
      me = null;
      renderLogin(first ? '' : (data && data.message) || '请重新登录');
      throw Object.assign(new ApiError('未登录'), { status: 401, silent: true });
    }
    if (!r.ok) throw Object.assign(new ApiError((data && data.message) || 'HTTP ' + r.status), { status: r.status, data });
    return data;
  }
  function fail(e) {
    if (e && e.silent) return;
    toast(e && e.message ? e.message : String(e), true);
  }

  // ------------------------------------------------------------------ login & shell
  function renderLogin(msg) {
    stopRefresh();
    const app = document.getElementById('app');
    const err = h('div', { class: 'err-text', text: msg || '' });
    const user = h('input', { type: 'text', name: 'username', autocomplete: 'username', value: 'admin' });
    const pass = h('input', { type: 'password', name: 'password', autocomplete: 'current-password' });
    const btn = h('button', { class: 'btn primary', type: 'submit' }, '登录');
    const form = h('form', { class: 'card login', onsubmit: async (e) => {
      e.preventDefault();
      btn.disabled = true;
      err.textContent = '';
      try {
        const d = await api('POST', 'login', { username: user.value.trim(), password: pass.value });
        csrf = d.csrf;
        me = d.user;
        pass.value = '';
        if (!location.hash || location.hash === '#/login') location.hash = '#/nodes';
        route();
      } catch (ex) {
        err.textContent = ex.message;
      } finally {
        btn.disabled = false;
      }
    } },
    h('h1', { text: 'PM监控 管理后台' }),
    h('div', { class: 'field' }, h('label', { class: 'lbl', text: '用户名' }), user),
    h('div', { class: 'field' }, h('label', { class: 'lbl', text: '密码' }), pass),
    err, btn,
    h('p', { class: 'help mt', html: '首次部署的初始密码保存在服务端配置目录的 <code>admin_initial_password.txt</code>。忘记密码可在服务器上执行 <code>stat_server -c config.toml --admin-passwd</code> 重设后重启服务。' }));
    app.replaceChildren(form);
    (msg ? pass : user).focus();
  }

  const NAV = [
    ['节点', [['#/nodes', '节点管理'], ['#/install', '批量安装 Client'], ['#/addr', '对外地址']]],
    ['配置', [
      ['#/config/server', '服务与上报'], ['#/config/timing', '状态与时间'], ['#/config/hosts', '静态节点'],
      ['#/config/hosts_group', '注册组模板'], ['#/config/notify', '通知'], ['#/config/webhook', 'Webhook'],
      ['#/config/appearance', '外观'], ['#/config/admin', '管理与会话'],
    ]],
    ['账户', [['#/account', '账户与安全']]],
  ];

  function shell(title, content) {
    const side = h('nav', { class: 'side' }, h('div', { class: 'brand', text: 'PM监控' }));
    const cur = location.hash.split('?')[0];
    for (const [sec, items] of NAV) {
      side.append(h('div', { class: 'sec', text: sec }));
      for (const [href, label] of items) {
        side.append(h('a', { href, class: cur === href || (href === '#/config/notify' && cur.startsWith('#/config/notify')) ? 'on' : '', onclick: () => side.classList.remove('open') }, label));
      }
    }
    side.append(h('div', { class: 'sec', text: '其他' }));
    side.append(h('a', { href: '/', target: '_blank', rel: 'noopener' }, '查看状态页 ↗'));
    const top = h('div', { class: 'topbar' },
      h('div', { class: 'actions' },
        h('button', { class: 'btn small menu-btn', type: 'button', onclick: () => side.classList.toggle('open') }, '☰'),
        h('h1', { text: title })),
      h('div', { class: 'actions' },
        h('span', { class: 'who', text: me ? `已登录：${me}` : '' }),
        h('button', { class: 'btn small', type: 'button', onclick: logout }, '退出')));
    const main = h('main', { class: 'main' }, top, content);
    document.getElementById('app').replaceChildren(h('div', { class: 'shell' }, side, main));
    return main;
  }

  async function logout() {
    try { await api('POST', 'logout', {}); } catch (e) { /* ignore */ }
    csrf = null;
    me = null;
    location.hash = '#/login';
    renderLogin('已退出登录');
  }

  function stopRefresh() {
    if (refreshTimer) clearInterval(refreshTimer);
    refreshTimer = null;
  }

  // ------------------------------------------------------------------ router
  async function route() {
    stopRefresh();
    document.getElementById('modal').classList.add('hidden');
    if (!csrf) {
      try {
        const s = await api('GET', 'session');
        csrf = s.csrf;
        me = s.user;
      } catch (e) {
        if (!e.silent) renderLogin();
        return;
      }
    }
    const hash = location.hash || '#/nodes';
    const [, page, sub] = hash.split('?')[0].split('/');
    try {
      if (page === 'nodes' || page === '' || page === 'login' || page === undefined) await pageNodes();
      else if (page === 'install') await pageInstall();
      else if (page === 'addr') await pageAddr();
      else if (page === 'config') await pageConfig(sub || 'server');
      else if (page === 'account') await pageAccount();
      else await pageNodes();
    } catch (e) { fail(e); }
  }
  window.addEventListener('hashchange', route);

  // ------------------------------------------------------------------ nodes
  async function pageNodes() {
    const wrap = h('div');
    const main = shell('节点管理', wrap);
    let data = null;
    let publicOrder = {};
    let editing = false;

    async function load() {
      if (editing) return;
      const [d, pub] = await Promise.all([
        api('GET', 'nodes'),
        fetch('/json/stats.json', { cache: 'no-store' }).then((r) => r.json()).catch(() => ({ servers: [] })),
      ]);
      data = d;
      publicOrder = {};
      (pub.servers || []).forEach((s, i) => { publicOrder[s.name] = i; });
      render();
    }

    function orderedIn(groupId) {
      const list = data.nodes.filter((n) => (n.group && data.groups.some((g) => g.id === n.group) ? n.group : '') === groupId);
      return list.sort((a, b) => {
        const ao = a.order ?? null;
        const bo = b.order ?? null;
        if (ao !== null && bo !== null) return ao - bo || (a.id < b.id ? -1 : 1);
        if (ao !== null) return -1;
        if (bo !== null) return 1;
        const pa = publicOrder[a.id] ?? 1e9;
        const pb = publicOrder[b.id] ?? 1e9;
        return pa - pb || (a.shown_name < b.shown_name ? -1 : 1);
      });
    }

    async function move(groupId, id, delta) {
      const ids = orderedIn(groupId).map((n) => n.id);
      const i = ids.indexOf(id);
      const j = i + delta;
      if (j < 0 || j >= ids.length) return;
      [ids[i], ids[j]] = [ids[j], ids[i]];
      try {
        await api('POST', 'nodes/reorder', { ids });
        toast('顺序已保存，状态页下一次刷新生效');
        await load();
      } catch (e) { fail(e); }
    }

    function editNode(n) {
      editing = true;
      const name = h('input', { type: 'text', value: n.display_name, placeholder: n.base_name, maxlength: 64 });
      const note = h('textarea', { rows: 4, maxlength: 2000 });
      note.value = n.note || '';
      const group = h('select', {}, h('option', { value: '' }, '未分组'),
        data.groups.map((g) => h('option', { value: g.id, selected: g.id === n.group ? 'selected' : null }, g.name)));
      const order = h('input', { type: 'number', step: 1, value: n.order ?? '', placeholder: '留空：按默认顺序' });
      const body = h('div', {},
        h('dl', { class: 'kv' }, h('dt', { text: '节点标识' }), h('dd', { class: 'mono', text: n.id }),
          h('dt', { text: '类型' }), h('dd', { text: n.kind === 'static' ? '静态节点' : `注册组 ${n.gid}` }),
          h('dt', { text: '主机名' }), h('dd', { text: n.host_name || '—' })),
        h('div', { class: 'field mt' }, h('label', { class: 'lbl', text: '显示名称' }), name,
          h('div', { class: 'help', text: `留空则显示默认名称「${n.base_name}」。改名不影响节点身份与认证。` })),
        h('div', { class: 'field mt' }, h('label', { class: 'lbl', text: '备注（仅管理员可见）' }), note),
        h('div', { class: 'field mt' }, h('label', { class: 'lbl', text: '展示分组' }), group),
        h('div', { class: 'field mt' }, h('label', { class: 'lbl', text: '组内排序值' }), order,
          h('div', { class: 'help', text: '整数，组内按升序排列，相同值按节点标识排序。' })));
      modal('编辑节点', body, [
        { label: '取消', onClick: () => { editing = false; } },
        { label: '保存', cls: 'primary', onClick: async () => {
          const o = order.value.trim() === '' ? null : Number(order.value);
          if (o !== null && !Number.isInteger(o)) { toast('排序值必须是整数', true); return false; }
          try {
            await api('POST', 'node', { id: n.id, display_name: name.value.trim(), note: note.value, group: group.value, order: o });
            toast('已保存，状态页下一次刷新生效');
            editing = false;
            await load();
          } catch (e) { fail(e); return false; }
          return true;
        } },
      ]);
    }

    async function forget(n) {
      if (!(await confirmBox('移除节点', `从列表中移除「${n.shown_name}」并删除其展示资料？该机器若再次上报，会以新节点身份重新出现。`, '移除', true))) return;
      try { await api('POST', 'node/forget', { id: n.id }); toast('已移除'); await load(); } catch (e) { fail(e); }
    }

    function editGroup(g) {
      editing = true;
      const name = h('input', { type: 'text', value: g ? g.name : '', maxlength: 64 });
      const order = h('input', { type: 'number', step: 1, value: g ? g.order : '' });
      modal(g ? '编辑分组' : '新建分组', h('div', {},
        h('div', { class: 'field' }, h('label', { class: 'lbl', text: '分组名称' }), name),
        h('div', { class: 'field mt' }, h('label', { class: 'lbl', text: '分组排序值' }), order,
          h('div', { class: 'help', text: '分组之间按此整数升序排列；未分组的节点排在最后。' }))), [
        { label: '取消', onClick: () => { editing = false; } },
        { label: '保存', cls: 'primary', onClick: async () => {
          try {
            const body = { id: g ? g.id : '', name: name.value };
            if (order.value.trim() !== '') body.order = Number(order.value);
            await api('POST', 'group', body);
            editing = false;
            toast('分组已保存');
            await load();
          } catch (e) { fail(e); return false; }
          return true;
        } },
      ]);
    }

    async function deleteGroup(g) {
      if (!(await confirmBox('删除分组', `删除分组「${g.name}」？组内节点将回到“未分组”，节点本身不受影响。`, '删除', true))) return;
      try { await api('POST', 'group/delete', { id: g.id }); toast('分组已删除'); await load(); } catch (e) { fail(e); }
    }

    function render() {
      const q = (wrap.querySelector('#node-filter') || {}).value || '';
      const counts = { online: 0, offline: 0, pending: 0, disabled: 0 };
      data.nodes.forEach((n) => { counts[n.status] = (counts[n.status] || 0) + 1; });
      const filter = h('input', { type: 'text', id: 'node-filter', placeholder: '按名称 / 标识 / 主机名 / IP 过滤', value: q,
        oninput: () => render() });

      const groupsCard = h('div', { class: 'card' },
        h('h2', {}, '展示分组', h('button', { class: 'btn small', type: 'button', onclick: () => editGroup(null) }, '+ 新建分组')),
        data.groups.length === 0 ? h('p', { class: 'help', text: '还没有分组。分组只影响后台与状态页的展示，不影响 Client 上报与注册组。' }) : null,
        data.groups.length ? h('div', { class: 'tbl-wrap' }, h('table', { class: 'tbl' },
          h('thead', {}, h('tr', {}, h('th', { text: '名称' }), h('th', { text: '排序值' }), h('th', { text: '节点数' }), h('th', {}))),
          h('tbody', {}, [...data.groups].sort((a, b) => a.order - b.order || (a.id < b.id ? -1 : 1)).map((g) => h('tr', {},
            h('td', { text: g.name }), h('td', { text: g.order }),
            h('td', { text: data.nodes.filter((n) => n.group === g.id).length }),
            h('td', { class: 'right' }, h('div', { class: 'actions' },
              h('button', { class: 'btn small', type: 'button', onclick: () => editGroup(g) }, '编辑'),
              h('button', { class: 'btn small danger', type: 'button', onclick: () => deleteGroup(g) }, '删除')))))))) : null);

      const tbody = h('tbody');
      const sections = [...data.groups].sort((a, b) => a.order - b.order || (a.id < b.id ? -1 : 1)).map((g) => [g.id, g.name]);
      sections.push(['', '未分组']);
      const ql = q.toLowerCase();
      for (const [gid, gname] of sections) {
        const list = orderedIn(gid);
        const shown = list.filter((n) => !ql || [n.shown_name, n.id, n.host_name, n.ip, n.note, n.gid].some((x) => (x || '').toLowerCase().includes(ql)));
        if (!list.length) continue;
        tbody.append(h('tr', { class: 'group-row' }, h('td', { colspan: 8 }, `${gname}（${list.length}）`)));
        shown.forEach((n) => {
          const idx = list.indexOf(n);
          const l = n.live;
          const statusText = { online: '在线', offline: '离线', pending: '待上线', disabled: '已禁用' }[n.status];
          tbody.append(h('tr', {},
            h('td', { class: 'nowrap' }, h('span', { class: 'dot ' + n.status }), statusText),
            h('td', {}, h('div', {}, h('b', { text: n.shown_name }), n.note ? h('span', { class: 'tag blue', title: n.note }, '备注') : null),
              h('div', { class: 'sub mono', text: n.id }), n.warning ? h('div', { class: 'sub', text: '⚠ ' + n.warning }) : null),
            h('td', {}, h('span', { class: 'tag', text: n.kind === 'static' ? '静态' : '注册组 ' + n.gid })),
            h('td', {}, h('div', { text: n.host_name || '—' }), h('div', { class: 'sub', text: [n.ip, n.os, n.arch].filter(Boolean).join(' · ') })),
            h('td', { class: 'nowrap' }, l ? `CPU ${Math.round(l.cpu)}% · 内存 ${bytes(l.memory_used)}/${bytes(l.memory_total)}` : '—'),
            h('td', { class: 'nowrap', title: fmtTime(n.last_seen) }, ago(n.last_seen, data.now)),
            h('td', { class: 'nowrap' }, n.order ?? h('span', { class: 'muted', text: '默认' })),
            h('td', { class: 'right' }, h('div', { class: 'actions' },
              h('button', { class: 'btn small', type: 'button', title: '上移', disabled: idx === 0 ? 'disabled' : null, onclick: () => move(gid, n.id, -1) }, '↑'),
              h('button', { class: 'btn small', type: 'button', title: '下移', disabled: idx === list.length - 1 ? 'disabled' : null, onclick: () => move(gid, n.id, 1) }, '↓'),
              h('button', { class: 'btn small', type: 'button', onclick: () => editNode(n) }, '编辑'),
              n.kind === 'group' && n.status !== 'online' ? h('button', { class: 'btn small danger', type: 'button', onclick: () => forget(n) }, '移除') : null))));
        });
      }

      const focused = document.activeElement && document.activeElement.id === 'node-filter';
      wrap.replaceChildren(
        h('div', { class: 'stats' },
          h('div', { class: 'stat' }, h('b', { text: data.nodes.length }), h('span', { text: '全部节点' })),
          h('div', { class: 'stat' }, h('b', { text: counts.online || 0 }), h('span', { text: '在线' })),
          h('div', { class: 'stat' }, h('b', { text: counts.offline || 0 }), h('span', { text: '离线' })),
          h('div', { class: 'stat' }, h('b', { text: counts.pending || 0 }), h('span', { text: '待上线（已配置未上报）' }))),
        groupsCard,
        h('div', { class: 'card' },
          h('h2', {}, '节点列表', h('span', { class: 'help', text: `离线阈值 ${data.offline_threshold} 秒 · 每 5 秒刷新` })),
          h('div', { class: 'actions' }, filter, h('a', { class: 'btn', href: '#/install' }, '+ 批量安装 Client')),
          data.nodes.length === 0 ? h('div', { class: 'banner info mt' }, '还没有节点。到「批量安装 Client」复制安装命令，在服务器上执行后节点会自动出现在这里。') :
            h('div', { class: 'tbl-wrap mt' }, h('table', { class: 'tbl' },
              h('thead', {}, h('tr', {}, ['状态', '名称 / 标识', '来源', '主机', '资源', '最近上报', '排序', ''].map((t) => h('th', { text: t })))),
              tbody))));
      if (focused) {
        const f = wrap.querySelector('#node-filter');
        f.focus();
        f.setSelectionRange(f.value.length, f.value.length);
      }
    }

    await load();
    refreshTimer = setInterval(() => load().catch(() => {}), 5000);
    return main;
  }

  // ------------------------------------------------------------------ install
  async function pageInstall() {
    const wrap = h('div');
    shell('批量安装 Client', wrap);
    const params = new URLSearchParams(location.hash.split('?')[1] || '');
    let target = params.get('target') || '';
    const q = new URLSearchParams();
    if (target) q.set('target', target);
    if (params.get('mode')) q.set('mode', params.get('mode'));
    const d = await api('GET', 'install' + (q.toString() ? '?' + q : ''));
    target = d.target;
    const mode = d.mode;
    const go = (t, m) => { location.hash = '#/install?target=' + encodeURIComponent(t) + '&mode=' + m; };
    const sel = h('select', { onchange: () => go(sel.value, mode) },
      d.groups.length ? h('optgroup', { label: '注册组（批量，推荐）' }, d.groups.map((g) => h('option', { value: 'group:' + g, selected: target === 'group:' + g ? 'selected' : null }, g))) : null,
      d.hosts.length ? h('optgroup', { label: '静态节点（单机）' }, d.hosts.map((n) => h('option', { value: 'host:' + n, selected: target === 'host:' + n ? 'selected' : null }, n))) : null);
    const isGroup = target.startsWith('group:');
    const c = d.commands;
    const modeSel = h('select', { onchange: () => go(target, modeSel.value) },
      h('option', { value: 'http', selected: mode === 'http' ? 'selected' : null }, 'HTTP（推荐）'),
      h('option', { value: 'grpc', selected: mode === 'grpc' ? 'selected' : null }, 'gRPC'));
    const reportUrl = c ? c.report_url : (mode === 'grpc' ? d.addrs.grpc_report_url : d.addrs.http_report_url);
    const reportSrc = c ? c.report_url_source : (mode === 'grpc' ? d.addrs.grpc_report_url_source : d.addrs.http_report_url_source);
    const rotateBtn = h('button', { class: 'btn danger', type: 'button', onclick: () => rotateKey(target.slice('group:'.length)) }, '重新生成密钥');
    const probeBox = h('div', {}, h('span', { class: 'muted', text: '检测中…' }));
    api('POST', 'addr/probe?mode=' + mode, {}).then((r) => {
      probeBox.replaceChildren(...r.results.map((x) => h('div', { class: x.ok ? 'test-out ok' : 'test-out bad' }, `${x.ok ? '✔' : '✘'} ${x.name}：${x.detail}`)),
        h('div', { class: 'help', text: '从服务端本机访问上面的地址并确认应答来自本服务端。' }));
    }).catch((e) => probeBox.replaceChildren(h('span', { class: 'muted', text: '检测失败：' + e.message })));
    const src = (s) => (s === 'config' ? h('span', { class: 'tag now', text: '已配置' }) : h('span', { class: 'tag restart', text: '按当前访问地址推导' }));

    wrap.replaceChildren(...[
      !d.groups.length && !d.hosts.length ? h('div', { class: 'banner warn' }, '还没有注册组或静态节点。先到「配置 → 注册组模板」新建一个注册组。') : null,
      h('div', { class: 'card' },
        h('h2', { text: '1. 选择安装对象' }),
        h('div', { class: 'grid' }, h('div', { class: 'field' }, h('label', { class: 'lbl', text: '注册组 / 静态节点' }), sel,
          h('div', { class: 'help', text: isGroup ? '同一注册组的所有机器使用完全相同的命令；每台机器首次运行时自动生成独立的节点身份。' : '静态节点命令只适用于这一台机器。' })),
          h('div', { class: 'field' }, h('label', { class: 'lbl', text: '上报方式' }), modeSel,
            h('div', { class: 'help', text: mode === 'grpc'
              ? `Client 通过 gRPC 长连接上报到服务端 ${d.grpc_port} 端口；目标机器需能访问该端口（防火墙 / 安全组放行）。安装脚本和安装包仍从安装入口地址（HTTP）下载。`
              : 'Client 每个周期向服务端 HTTP 端口 POST 一次，与后台共用同一端口，可直接经反向代理 / HTTPS 转发。' })))),
      h('div', { class: 'card' },
        h('h2', {}, '2. 核对地址', h('a', { class: 'btn small', href: '#/addr' }, '修改')),
        h('dl', { class: 'kv' },
          h('dt', { text: '安装入口地址' }), h('dd', {}, h('code', { text: d.addrs.panel_url }), ' ', src(d.addrs.panel_url_source),
            h('div', { class: 'help', text: '目标机器从这里下载安装脚本与 Client 安装包。' })),
          h('dt', { text: 'Client 上报地址' }), h('dd', {}, h('code', { text: reportUrl }), ' ',
            reportSrc === 'config' ? src('config')
              : mode === 'grpc' ? h('span', { class: 'tag now', text: `按上报域名 + gRPC 监听端口 ${d.grpc_port} 推导` })
              : d.addrs.panel_url_source === 'config' ? h('span', { class: 'tag now', text: '按安装入口地址推导' }) : src(reportSrc),
            h('div', { class: 'help', text: 'Client 安装后实际连接的地址（写入 systemd 启动参数）。' })),
          h('dt', { text: '可达性' }), h('dd', {}, probeBox),
          h('dt', { text: '安装目录' }), h('dd', {}, h('code', { text: d.workspace })),
          h('dt', { text: 'Client 安装包' }), h('dd', {}, d.packages.map((p) => h('div', {},
            p.present ? '✔ ' : '✘ ', h('code', { text: p.file }), p.present ? '' : h('span', { class: 'muted', text: '（缺失）' }))),
            h('div', { class: 'help', text: '存放目录：' + d.dist_dir })))),
      h('div', { class: 'card' },
        h('h2', { text: '3. 复制命令到目标服务器执行' }),
        c && c.warnings.length ? h('div', { class: 'banner warn' }, c.warnings.map((w) => h('div', { text: '⚠ ' + w }))) : null,
        c && c.blocked ? h('div', { class: 'banner warn' }, h('div', { text: '⚠ ' + c.blocked })) : null,
        c && !c.blocked ? h('div', {},
          h('div', { class: 'help', text: '以 root 执行（非 root 请在 bash 前加 sudo）。已在 Debian 13 amd64 验收：' }),
          h('div', { class: 'cmd' }, h('pre', { text: c.curl }), h('button', { class: 'btn primary', type: 'button', onclick: () => copyText(c.curl) }, '复制')),
          h('div', { class: 'help', text: '没有 curl 的机器可使用 wget：' }),
          h('div', { class: 'cmd' }, h('pre', { text: c.wget }), h('button', { class: 'btn', type: 'button', onclick: () => copyText(c.wget) }, '复制')),
          h('ul', { class: 'help' },
            h('li', { text: '命令包含注册组口令，请仅在可信渠道传递。' }),
            isGroup ? h('li', { text: '可用 pssh、ansible、云厂商批量命令等工具把同一条命令并行下发到几十台服务器；无需逐台修改。' }) : null,
            h('li', { text: '脚本会安装并启用 systemd 服务 stat_client（开机自启、异常自动重启），然后确认服务端已收到首次上报。' }),
            h('li', { text: '重复执行同一命令是安全的：会升级 Client 并保留本机已有的节点身份。' }),
            h('li', { text: '已安装的节点改用另一种上报方式：在该机器上执行另一种方式的命令即可，节点身份不变。' }))) : c ? null : h('p', { class: 'help', text: '请先选择安装对象。' })),
      isGroup ? h('div', { class: 'card' },
        h('h2', { text: '通讯密钥' }),
        h('p', { class: 'help', text: '安装命令中的 pass= 就是该注册组的通讯密钥（随机生成）。命令泄露时可重新生成：旧密钥立即失效，用旧密钥安装的 Client 会离线，在这些机器上执行新命令即可恢复，节点身份不变。' }),
        h('div', { class: 'actions' }, rotateBtn)) : null].filter(Boolean));
  }

  async function rotateKey(gid) {
    if (!(await confirmBox('重新生成通讯密钥',
      `为注册组「${gid}」生成新的随机密钥？旧安装命令立即失效，已用旧密钥安装的 Client 将无法上报（显示离线），需要在这些机器上重新执行新命令。`,
      '重新生成', true))) return;
    try {
      await api('POST', 'install/rotate', { gid });
      toast('已生成新密钥，请复制新的安装命令');
      await pageInstall();
    } catch (e) { toast(e.message, true); }
  }

  // ------------------------------------------------------------------ addr
  async function pageAddr() {
    const wrap = h('div');
    shell('对外地址', wrap);
    const d = await api('GET', 'addr');
    const p = d.parsed;
    const hasUrl = !!d.server_url;
    let mode = hasUrl ? 'explicit' : 'auto';
    let changeScheme = !hasUrl;
    const portOf = (a) => { const m = /:(\d+)$/.exec(a || ''); return m ? Number(m[1]) : null; };
    const syncBox = h('input', { type: 'checkbox' });

    const scheme = h('select', {}, ['http', 'https', 'grpc', 'grpcs'].map((s) => h('option', { value: s, selected: p && p.scheme === s ? 'selected' : null }, s)));
    const domain = h('input', { type: 'text', value: p ? p.domain : '', placeholder: 'probe.example.com 或 203.0.113.10' });
    const port = h('input', { type: 'number', min: 1, max: 65535, value: p && p.port ? p.port : '' });
    const path = h('input', { type: 'text', value: p ? p.path : '/report' });
    const panel = h('input', { type: 'text', value: d.panel_url, placeholder: '留空：按访问后台的地址推导，如 https://status.example.com' });
    const preview = h('code');
    const panelPreview = h('code');
    const panelHint = h('div', { class: 'help' });
    const probeOut = h('div', { class: 'mt' });
    const errBox = h('div', { class: 'err-text' });

    function defaultPort(s) { return { http: 80, https: 443, grpc: 9394, grpcs: 9394 }[s]; }
    function compose() {
      if (mode === 'auto') return panel.value.trim() ? panelEffective() + '/report（按安装入口地址推导）' : (d.panel_url ? '' : d.resolved.report_url) + '（按 Client 访问安装入口的地址推导）';
      const host = domain.value.trim().includes(':') ? `[${domain.value.trim()}]` : domain.value.trim();
      const pt = port.value ? ':' + port.value : '';
      if (!changeScheme && hasUrl) return `${p.scheme}://${host}${pt}${p.path || ''}`;
      const s = scheme.value;
      const pa = s.startsWith('http') ? path.value || '/report' : '';
      return `${s}://${host}${pt}${pa}`;
    }
    function validate() {
      if (mode === 'auto') return '';
      const v = domain.value.trim();
      if (!v) return '请填写域名或 IP';
      if (/[\/*?#\s@]/.test(v)) return '域名不能包含路径、通配符或空格';
      if (v === '0.0.0.0' || v === '::' || v === '[::]') return '不能使用通配监听地址';
      if (port.value) {
        const n = Number(port.value);
        if (!Number.isInteger(n) || n < 1 || n > 65535) return '端口范围为 1–65535';
      }
      return '';
    }
    // what the server stores for the typed value (see normalize_panel_url)
    function panelEffective() {
      let v = panel.value.trim().replace(/\/+$/, '');
      if (!v) return d.resolved.panel_url.replace(/\/$/, '');
      if (!v.includes('://')) {
        const hasPort = v.startsWith('[') ? /\]:\d+$/.test(v) : (v.match(/:/g) || []).length === 1;
        v = 'http://' + v + (hasPort || !d.http_port ? '' : ':' + d.http_port);
      }
      return v;
    }
    function refreshPanelHint() {
      panelHint.replaceChildren();
      panelHint.className = 'help';
      // an empty field derives the address from how the admin reached us (already mapped/proxied)
      if (!panel.value.trim() || !d.http_port) return;
      let u;
      try { u = new URL(panelEffective()); } catch (e) { return; }
      if (u.protocol === 'http:') {
        const p = u.port ? Number(u.port) : 80;
        if (p === d.http_port) { panelHint.textContent = `端口 ${p} 与服务端 HTTP 监听端口一致，可直接访问。`; return; }
        panelHint.className = 'banner warn';
        const fixed = `http://${u.host.replace(/:\d+$/, '')}:${d.http_port}`;
        panelHint.append(`该地址访问的是 ${p} 端口，而服务端 HTTP 监听端口是 ${d.http_port}。只有前面有反向代理或端口转发（${p} → ${d.http_port}）时才能这样填，否则目标机器打不开安装命令。`,
          h('button', { class: 'btn small', type: 'button', onclick: () => { panel.value = fixed; refresh(); } }, `改为 ${fixed}`));
      } else if (u.protocol === 'https:') {
        panelHint.textContent = `https 需要反向代理（Nginx、Caddy 等）为该域名提供证书，并转发到本机 HTTP 端口 ${d.http_port}；服务端自身不会为域名申请证书。`;
      }
    }
    async function runProbe() {
      probeOut.replaceChildren(h('span', { class: 'muted', text: '检测中…（从服务端本机访问已保存的地址）' }));
      try {
        const r = await api('POST', 'addr/probe', {});
        probeOut.replaceChildren(...r.results.map((x) => h('div', { class: x.ok ? 'test-out ok' : 'test-out bad' },
          `${x.ok ? '✔' : '✘'} ${x.name} ${x.url}：${x.detail}`)),
        r.results.some((x) => !x.ok) ? h('div', { class: 'help', text: '检测从服务端本机发起。少数网络环境下本机访问不了自己的公网地址（NAT 回环），此时请在另一台机器上执行 curl -sS <安装入口地址>/i/ping 复核，返回 serverstatus 开头即正常。' }) : null);
      } catch (e) { probeOut.replaceChildren(h('div', { class: 'test-out bad', text: '✘ ' + e.message })); }
    }
    function curScheme() { return (!changeScheme && hasUrl) ? p.scheme : scheme.value; }
    function listenFor(sc) { return sc === 'http' ? ['http_addr', d.http_addr] : (sc === 'grpc' || sc === 'grpcs') ? ['grpc_addr', d.grpc_addr] : null; }
    function refreshListen() {
      const sc = curScheme();
      const l = listenFor(sc);
      const want = port.value ? Number(port.value) : defaultPort(sc);
      listenRow.classList.toggle('hidden', mode !== 'explicit');
      if (!l) {
        syncLabel.classList.add('hidden');
        listenHint.textContent = 'https 由反向代理（Nginx、Caddy 等）提供证书，并转发到本机 HTTP 端口 ' + d.http_addr + '；本机监听端口无需修改。';
        listenHint.className = 'help';
        return;
      }
      syncLabel.classList.remove('hidden');
      syncText.textContent = `同时把本机监听端口 ${l[0]} 改为 ${want}（${l[1]} → ${l[1].replace(/:\d+$/, ':' + want)}，重启服务端后生效）`;
      const same = portOf(l[1]) === want;
      syncBox.disabled = same;
      if (same) syncBox.checked = false;
      listenHint.className = same || syncBox.checked ? 'help' : 'banner warn';
      listenHint.textContent = same ? `对外端口与本机监听端口一致（${l[0]} = ${l[1]}）。`
        : syncBox.checked ? '' : `对外端口 ${want} 与本机监听端口 ${l[1]} 不一致。只有在前面有反向代理或端口转发（如 ${want} → ${portOf(l[1])}）时才能这样配置，否则 Client 会连不上；没有的话请勾选上面的选项。`;
    }
    function refresh() {
      refreshListen();
      preview.textContent = compose();
      panelPreview.textContent = panelEffective() + '/i?…';
      refreshPanelHint();
      errBox.textContent = validate();
      explicitBox.classList.toggle('hidden', mode !== 'explicit');
      schemeRow.classList.toggle('hidden', !changeScheme);
      pathRow.classList.toggle('hidden', !changeScheme || !scheme.value.startsWith('http'));
      fixedRow.classList.toggle('hidden', changeScheme);
    }
    [domain, port, path, panel].forEach((el) => el.addEventListener('input', refresh));
    scheme.addEventListener('change', () => {
      if (!port.value || [80, 443, 9394].includes(Number(port.value))) port.value = defaultPort(scheme.value);
      refresh();
    });

    const radio = (v, label) => h('label', { class: 'check' }, h('input', { type: 'radio', name: 'mode', value: v, checked: mode === v, onchange: () => { mode = v; refresh(); } }), label);
    const schemeRow = h('div', { class: 'field' }, h('label', { class: 'lbl', text: '协议' }), scheme,
      h('div', { class: 'help', text: 'http/https 上报到 HTTP 端口的 /report；grpc/grpcs 连接 gRPC 端口。' }));
    const pathRow = h('div', { class: 'field' }, h('label', { class: 'lbl', text: '路径' }), path);
    const fixedRow = h('div', { class: 'field wide' }, h('div', { class: 'help' },
      '保留当前协议 ', h('code', { text: p ? p.scheme : '' }), '、路径 ', h('code', { text: (p && p.path) || '（无）' }),
      ' 与 TLS 设置，只替换域名和端口。', h('button', { class: 'btn small', type: 'button', onclick: () => { changeScheme = true; refresh(); } }, '改用其他协议')));
    const explicitBox = h('div', { class: 'grid mt' },
      fixedRow, schemeRow,
      h('div', { class: 'field' }, h('label', { class: 'lbl', text: 'API 域名 / IP' }), domain,
        h('div', { class: 'help', text: 'Client 保存域名，每次建立连接时通过 DNS 解析；也可以填 IP。' })),
      h('div', { class: 'field' }, h('label', { class: 'lbl', text: '对外端口' }), port,
        h('div', { class: 'help', text: `可与本机监听端口不同（当前监听 HTTP ${d.http_addr}，gRPC ${d.grpc_addr}）。留空使用协议默认端口。` })),
      pathRow);
    const syncText = h('span');
    const syncLabel = h('label', { class: 'check' }, syncBox, syncText);
    const listenHint = h('div', { class: 'help' });
    const listenRow = h('div', { class: 'mt' }, syncLabel, listenHint);
    syncBox.addEventListener('change', refresh);

    const save = h('button', { class: 'btn primary', type: 'button', onclick: async () => {
      const v = validate();
      if (v) { errBox.textContent = v; return; }
      save.disabled = true;
      try {
        const sync = mode === 'explicit' && syncBox.checked && !syncBox.disabled;
        const body = { version: d.version, mode, domain: domain.value.trim(), port: port.value ? Number(port.value) : (sync ? defaultPort(curScheme()) : null), panel_url: panel.value.trim(), sync_listen: sync };
        if (mode === 'explicit' && changeScheme) { body.scheme = scheme.value; body.path = scheme.value.startsWith('http') ? (path.value || '/report') : ''; }
        const r = await api('POST', 'addr', body);
        toast('已保存。安装入口：' + (r.panel_url || '按访问后台的地址推导') + '；上报地址：' + (r.server_url || '自动推导') + (r.restart_pending && r.restart_pending.length ? '；监听端口重启服务端后生效' : ''));
        await pageAddr();
      } catch (e) {
        errBox.textContent = e.message;
        if (e.status === 409) errBox.textContent += '（请刷新页面后重试）';
      } finally { save.disabled = false; }
    } }, '保存');

    const pend = (d.restart_pending || []).filter((x) => x.field === 'http_addr' || x.field === 'grpc_addr');
    wrap.replaceChildren(...[
      pend.length ? h('div', { class: 'banner warn' }, '监听端口已保存但尚未生效，请重启服务端（systemctl restart stat_server，Docker 用 docker restart）后再复制安装命令：',
        pend.map((x) => h('div', { class: 'mono', text: `${x.field}: 当前运行 ${x.running} → 已保存 ${x.saved}` }))) : null,
      h('div', { class: 'banner info' }, '这里配置的是 Client 一键安装后实际访问的地址。修改只影响此后执行的安装命令；已安装的 Client 需重新执行安装命令才会使用新地址。'),
      h('div', { class: 'card' },
        h('h2', { text: 'Client 上报地址（server_url）' }),
        h('div', { class: 'actions' }, radio('explicit', '指定域名和端口'), radio('auto', '自动推导（按 Client 访问安装入口的地址生成 http(s)://域名/report）')),
        explicitBox,
        listenRow,
        h('div', { class: 'mt' }, '最终上报地址预览：', preview)),
      h('div', { class: 'card' },
        h('h2', { text: '安装入口地址（[web] panel_url）' }),
        h('div', { class: 'field' }, panel,
          h('div', { class: 'help', text: `目标机器下载安装脚本和 Client 包所用的地址，即本后台/状态页的公网地址。只填域名（如 status.example.com）时自动补成 http://域名:${d.http_port || 'HTTP 监听端口'}；经反向代理时填完整地址，如 https://status.example.com。域名只需解析到本机 IP，服务端不按域名区分请求，无需额外绑定。` })),
        panelHint,
        h('div', { class: 'mt' }, '安装入口预览：', panelPreview)),
      errBox,
      h('div', { class: 'actions' }, save,
        h('button', { class: 'btn', type: 'button', onclick: runProbe }, '检测可达性'),
        h('a', { class: 'btn', href: '#/install' }, '去生成安装命令 →')),
      probeOut].filter(Boolean));
    refresh();
  }

  // ------------------------------------------------------------------ config
  let CFG = null; // { data, doc, form }

  async function loadConfig() {
    const data = await api('GET', 'config');
    CFG = { data, doc: data.doc || {}, form: clone(data.doc || {}) };
    return CFG;
  }

  function statusBanners(reloadAfter) {
    const d = CFG.data;
    const out = h('div');
    const reloadBtn = h('button', { class: 'btn small', type: 'button', onclick: async () => {
      reloadBtn.disabled = true;
      try {
        await api('POST', 'config/reload', {});
        toast('已重新载入磁盘上的配置');
        await reloadAfter();
      } catch (e) {
        toast(e.message, true);
      } finally { reloadBtn.disabled = false; }
    } }, '从磁盘重新载入');
    out.append(h('div', { class: 'banner info' },
      h('div', {}, '配置文件：', h('code', { text: d.path }), d.env_mode ? '（云模式，来自环境变量，只读）' : ''),
      h('div', { class: 'help' }, `磁盘版本 ${String(d.version).slice(0, 8)} · 运行中版本 ${String(d.running_version).slice(0, 8)} · 手工编辑文件后点击右侧按钮生效 `, reloadBtn)));
    if (d.read_error) out.append(h('div', { class: 'banner bad', text: '读取失败：' + d.read_error }));
    if (d.parse_errors && d.parse_errors.length) {
      out.append(h('div', { class: 'banner bad' }, h('b', { text: '磁盘上的配置文件无效，服务端继续使用上次有效配置：' }),
        d.parse_errors.map((e) => h('div', { class: 'mono', text: (e.line ? `第 ${e.line} 行第 ${e.column} 列：` : '') + (e.field ? e.field + '：' : '') + e.message }))));
    } else if (d.version !== d.running_version) {
      out.append(h('div', { class: 'banner warn', text: '磁盘上的配置已被修改（手工编辑或其他管理员），尚未载入运行。点击“从磁盘重新载入”使其生效。' }));
    }
    if (d.writable) out.append(h('div', { class: 'banner bad', text: '无法保存：' + d.writable }));
    if (d.restart_pending && d.restart_pending.length) {
      out.append(h('div', { class: 'banner warn' }, h('b', { text: '以下设置已保存，重启服务端后生效：' }),
        d.restart_pending.map((p) => h('div', { class: 'mono', text: `${p.field}: 当前运行 ${p.running} → 已保存 ${p.saved}` })),
        h('div', { class: 'help', text: '执行 systemctl restart stat_server（或重启容器）' })));
    }
    if (d.warnings && d.warnings.length) out.append(h('div', { class: 'banner warn' }, d.warnings.map((w) => h('div', { text: '⚠ ' + w }))));
    return out;
  }

  const EFFECT = { now: ['立即生效', 'now'], restart: ['重启后生效', 'restart'], install: ['影响新安装', 'blue'] };
  const effectTag = (e) => (e ? h('span', { class: 'tag ' + EFFECT[e][1], text: EFFECT[e][0] }) : null);

  // render one scalar field bound to obj[path]
  function fieldEditor(f, getV, setV, origV, opts) {
    opts = opts || {};
    const box = h('div', { class: 'field' + (f.wide || f.type === 'multiline' || f.type === 'kv' ? ' wide' : '') });
    const err = h('div', { class: 'err' });
    const norm = (x) => (x === undefined || x === null ? (f.def === undefined ? null : f.def) : x);
    const mark = () => box.classList.toggle('changed', isSecret(getV()) ? !!(getV().replace || getV().clear) : !eq(norm(getV()), norm(origV)));
    const label = h('label', { class: 'lbl' }, f.label, f.unit ? h('span', { class: 'muted', text: `（${f.unit}）` }) : null,
      effectTag(f.effect), opts.showPath === false ? null : h('span', { class: 'path mono', text: (f.path || [f.key]).join('.') }));
    let input;
    const v = getV();
    switch (f.type) {
      case 'bool':
        input = h('label', { class: 'check' }, h('input', { type: 'checkbox', checked: v ?? f.def, onchange: (e) => { setV(e.target.checked); mark(); } }), '是');
        break;
      case 'number':
        input = h('input', { type: 'number', step: 1, min: f.min, max: f.max, value: v ?? '', placeholder: f.def !== undefined ? `默认 ${f.def}` : '',
          oninput: (e) => { setV(e.target.value === '' ? null : Number(e.target.value)); mark(); } });
        break;
      case 'select':
        input = h('select', { onchange: (e) => { setV(f.num ? Number(e.target.value) : e.target.value); mark(); } },
          f.options.map(([val, txt]) => h('option', { value: val, selected: String(v ?? f.def) === String(val) ? 'selected' : null }, txt)));
        break;
      case 'multiline':
        input = h('textarea', { rows: f.rows || 6, oninput: (e) => { setV(e.target.value); mark(); } });
        input.value = v ?? '';
        break;
      case 'secret': {
        const cur = isSecret(v) ? v : { __secret: true, set: false };
        const state = h('span', { class: 'state' });
        const inp = h('input', { type: 'password', autocomplete: 'new-password', placeholder: cur.set ? '已设置，留空保持不变' : '未设置，输入以设置' });
        const showState = () => {
          const c = getV() || {};
          state.textContent = c.clear ? '将清空' : c.replace ? '将替换' : c.set ? '已设置' : '未设置';
        };
        inp.addEventListener('input', () => { const c = { ...(getV() || cur) }; delete c.clear; if (inp.value) c.replace = inp.value; else delete c.replace; setV(c); showState(); mark(); });
        const clearBtn = (f.optional || f.clearTo !== undefined) && cur.set ? h('button', { class: 'btn small danger', type: 'button', onclick: () => {
          const c = { ...(getV() || cur), clear: true };
          delete c.replace;
          inp.value = '';
          setV(c);
          showState();
          mark();
        } }, '清空') : null;
        input = h('div', { class: 'secret-box' }, inp, state, clearBtn);
        setV(isSecret(v) ? v : cur);
        showState();
        break;
      }
      case 'kv': {
        const listBox = h('div');
        const rows = Object.entries(v || {}).map(([k, val]) => [k, val]);
        const sync = () => {
          const o = {};
          rows.forEach(([k, val]) => { if (k.trim()) o[k.trim()] = val; });
          setV(o);
          mark();
        };
        const draw = () => {
          listBox.replaceChildren(...rows.map((r, i) => h('div', { class: 'kv-row' },
            h('input', { type: 'text', value: r[0], placeholder: 'Header 名', oninput: (e) => { r[0] = e.target.value; sync(); } }),
            h('input', { type: 'text', value: r[1], placeholder: '值', oninput: (e) => { r[1] = e.target.value; sync(); } }),
            h('button', { class: 'btn small danger', type: 'button', onclick: () => { rows.splice(i, 1); draw(); sync(); } }, '删除'))),
          h('button', { class: 'btn small', type: 'button', onclick: () => { rows.push(['', '']); draw(); } }, '+ 添加请求头'));
        };
        draw();
        input = listBox;
        break;
      }
      default:
        input = h('input', { type: 'text', value: v ?? '', placeholder: f.def ? `默认 ${f.def}` : '', oninput: (e) => { setV(e.target.value); mark(); } });
    }
    box.append(label, input);
    if (f.help) box.append(h('div', { class: 'help', text: f.help }));
    if (opts.effective !== undefined && opts.effective !== null && String(opts.effective) !== String(v ?? '')) {
      box.append(h('div', { class: 'help' }, '当前有效值：', h('b', { text: String(opts.effective) }), v === undefined || v === null ? '（未设置，使用默认）' : '（已按规则修正）'));
    }
    box.append(err);
    box._err = err;
    box._field = f;
    mark();
    return box;
  }

  function validateScalar(f, v) {
    if (f.type === 'number' && v !== null && v !== undefined) {
      if (!Number.isInteger(v)) return '必须是整数';
      if (f.min !== undefined && v < f.min) return `不能小于 ${f.min}`;
      if (f.max !== undefined && v > f.max) return `不能大于 ${f.max}`;
    }
    if (f.check === 'socket' && v) {
      if (!/^(\d{1,3}(\.\d{1,3}){3}|\[[0-9a-fA-F:.]+\]):\d{1,5}$/.test(v)) return '格式应为 IP:端口，如 0.0.0.0:8080 或 [::]:8080';
      const port = Number(v.split(':').pop());
      if (port < 1 || port > 65535) return '端口范围为 1–65535';
    }
    return '';
  }

  function secretValue(f, v) {
    if (!isSecret(v)) return undefined;
    if (v.replace) return v.replace;
    if (v.clear) return f.optional ? null : (f.clearTo ?? '');
    return undefined;
  }

  // ops for plain fields of the given sections
  function scalarOps(fields, wholeSection) {
    const set = [];
    for (const f of fields) {
      const cur = getPath(CFG.form, f.path);
      const orig = getPath(CFG.doc, f.path);
      if (f.type === 'secret') {
        const sv = secretValue(f, cur);
        if (sv !== undefined) set.push({ path: f.path, value: sv });
        continue;
      }
      if (!eq(cur, orig)) set.push({ path: f.path, value: cur === undefined ? null : cur });
    }
    if (set.length && wholeSection && getPath(CFG.doc, [wholeSection]) === undefined) {
      // a section created from scratch must contain every field the server requires
      for (const f of fields) {
        if (set.some((o) => eq(o.path, f.path))) continue;
        const cur = getPath(CFG.form, f.path);
        if (f.type === 'secret') set.push({ path: f.path, value: '' });
        else set.push({ path: f.path, value: cur ?? f.def });
      }
    }
    return set;
  }

  function arrayOp(spec, items, origItems) {
    const out = [];
    let changed = items.length !== origItems.length;
    items.forEach((it, i) => {
      const o = {};
      const orig = it._orig !== undefined ? origItems[it._orig] : null;
      if (it._orig !== undefined) o._orig = it._orig;
      if (it._orig !== i) changed = true;
      for (const f of spec.fields) {
        const cur = it[f.key];
        if (f.type === 'secret') {
          const sv = secretValue(f, cur);
          if (sv !== undefined) { o[f.key] = sv; changed = true; }
          continue;
        }
        const base = orig ? (orig[f.key] ?? (f.type === 'kv' ? undefined : f.def)) : undefined;
        let val = cur === undefined && orig ? base : cur;
        if (f.optional && (val === '' || val === undefined)) val = null;
        if (!orig) {
          if (val !== undefined && val !== null) o[f.key] = val;
          else if (!f.optional && f.def !== undefined) o[f.key] = f.def;
          changed = true;
        } else if (!eq(val ?? null, base ?? null)) {
          if (!(val === null && orig[f.key] === undefined)) { o[f.key] = val; changed = true; }
        }
      }
      out.push(o);
    });
    return changed ? { path: spec.path, items: out } : null;
  }

  async function saveConfig(set, arrays, onDone, fieldsForDiff) {
    if (!set.length && !arrays.length) { toast('没有需要保存的修改'); return; }
    try {
      const r = await api('POST', 'config', { version: CFG.data.version, set, arrays });
      toast(r.changed ? `已保存（原文件已备份）${r.restart_pending && r.restart_pending.length ? '；部分设置重启后生效' : ''}` : '没有变化');
      await onDone();
    } catch (e) {
      if (e.status === 409) return showConflict(fieldsForDiff, onDone);
      if (e.data && e.data.errors) {
        modal('保存失败：配置校验未通过', h('div', {}, h('p', { class: 'help', text: '文件未被修改。请修正以下问题：' }),
          e.data.errors.map((x) => h('div', { class: 'banner bad mono', text: (x.field ? x.field + '：' : '') + (x.line ? `第 ${x.line} 行：` : '') + x.message }))), [{ label: '知道了', cls: 'primary' }]);
      } else fail(e);
    }
  }

  async function showConflict(fields, onDone) {
    const mine = clone(CFG.form);
    const fresh = await api('GET', 'config');
    const rows = [];
    const show = (v) => (isSecret(v) ? (v.replace ? '（新值，已隐藏）' : v.clear ? '（清空）' : v.set ? '（已设置）' : '（未设置）') : typeof v === 'object' ? JSON.stringify(v, null, 1) : String(v ?? '（未设置）'));
    for (const f of fields || []) {
      const a = getPath(mine, f.path);
      const b = getPath(fresh.doc || {}, f.path);
      const o = getPath(CFG.doc, f.path);
      if (!eq(a, o) || !eq(b, o)) rows.push([f.path.join('.'), show(a), show(b)]);
    }
    const body = h('div', {},
      h('p', { text: '打开页面后，配置文件被其他管理员或手工编辑修改过。为避免覆盖，这次保存已取消。下面列出你的输入与磁盘上最新值的差异，请重新载入后再次修改。' }),
      rows.length ? h('div', { class: 'tbl-wrap' }, h('table', { class: 'tbl diff' },
        h('thead', {}, h('tr', {}, h('th', { text: '字段' }), h('th', { text: '你的输入' }), h('th', { text: '磁盘最新值' }))),
        h('tbody', {}, rows.map((r) => h('tr', {}, r.map((c) => h('td', { text: c }))))))) : h('p', { class: 'help', text: '（差异位于本页以外的字段）' }));
    modal('配置冲突', body, [
      { label: '保留我的输入，稍后再说' },
      { label: '载入最新配置', cls: 'primary', onClick: async () => { await onDone(); } },
    ]);
  }

  async function pageConfig(sub) {
    await loadConfig();
    const titleMap = { hosts: '静态节点', hosts_group: '注册组模板', notify: '通知', webhook: 'Webhook' };
    const sec = S.sections.find((s) => s.id === sub);
    const title = titleMap[sub] || (sec && sec.title) || '配置';
    const wrap = h('div');
    shell(title, wrap);
    const again = () => pageConfig(sub);
    wrap.append(statusBanners(again));
    if (!CFG.data.doc) return;

    if (sub === 'hosts' || sub === 'hosts_group') return renderArrayPage(wrap, S.arrays[sub], [], again);
    if (sub === 'webhook') return renderArrayPage(wrap, S.arrays.receiver, [S.webhookEnabled], again);

    const sections = sub === 'notify' ? S.sections.filter((s) => ['tgbot', 'wechat', 'email', 'log'].includes(s.id)) : [sec];
    const editors = [];
    for (const s of sections) {
      const card = h('div', { class: 'card' }, h('h2', { text: s.title }), s.intro ? h('p', { class: 'help', text: s.intro }) : null);
      const grid = h('div', { class: 'grid' });
      for (const f of s.fields) {
        const eff = f.floor !== undefined ? CFG.data.effective[f.path[0]] : undefined;
        const ed = fieldEditor(f, () => getPath(CFG.form, f.path), (v) => setPath(CFG.form, f.path, v), getPath(CFG.doc, f.path), { effective: eff });
        editors.push(ed);
        grid.append(ed);
      }
      card.append(grid);
      if (['tgbot', 'wechat', 'email', 'log'].includes(s.id)) card.append(notifyTestRow(s.id));
      if (s.id === 'admin') card.append(h('p', { class: 'help mt' }, '修改管理员密码、轮换会话密钥请到 ', h('a', { href: '#/account' }, '账户与安全'), '。'));
      if (s.id === 'server') card.append(h('p', { class: 'help mt' }, 'Client 上报地址（server_url）与安装入口地址在 ', h('a', { href: '#/addr' }, '对外地址'), ' 页设置。'));
      if (s.id === 'appearance') {
        card.append(h('div', { class: 'mt' }, h('b', { text: '主题资源状态：' }),
          (CFG.data.themes || []).map((t) => h('div', {}, t.available ? '✔ ' : '✘ ', t.id, t.available ? ' ' : '（资源缺失，选择后将回退默认主题）',
            h('a', { href: '/?theme=' + t.id, target: '_blank', rel: 'noopener' }, '预览 ↗')))));
      }
      wrap.append(card);
    }
    const saveBtn = h('button', { class: 'btn primary', type: 'button', onclick: async () => {
      let bad = false;
      for (const ed of editors) {
        const f = ed._field;
        const msg = validateScalar(f, getPath(CFG.form, f.path));
        ed._err.textContent = msg;
        ed.classList.toggle('invalid', !!msg);
        if (msg) bad = true;
      }
      if (bad) { toast('请先修正标红的字段', true); return; }
      const set = [];
      for (const s of sections) set.push(...scalarOps(s.fields, S.wholeSections.includes(s.id) ? s.id : null));
      saveBtn.disabled = true;
      await saveConfig(set, [], again, sections.flatMap((s) => s.fields));
      saveBtn.disabled = false;
    } }, '保存');
    wrap.append(h('div', { class: 'savebar' }, saveBtn, h('button', { class: 'btn', type: 'button', onclick: again }, '放弃修改'),
      h('span', { class: 'info', text: '保存前会重新校验整个配置并备份原文件；蓝色边框为已修改字段。' })));
  }

  // "send test message" for one notification channel; uses the saved (running) configuration
  function notifyTestRow(kind) {
    const out = h('div', { class: 'test-out' });
    const btn = h('button', { class: 'btn small', type: 'button', onclick: async () => {
      btn.disabled = true;
      out.className = 'test-out';
      out.textContent = '发送中…';
      try {
        const d = await api('POST', 'notify/test', { kind });
        out.className = 'test-out ok';
        out.textContent = '✔ 已送达\n' + (d.detail || '');
      } catch (e) {
        if (e.silent) return;
        out.className = 'test-out bad';
        out.textContent = '✘ ' + e.message;
      } finally {
        btn.disabled = false;
      }
    } }, '发送测试消息');
    return h('div', { class: 'mt' }, btn,
      h('span', { class: 'help', text: '  使用已保存的配置，发送一条“测试节点上线”的消息；修改后请先保存。' }), out);
  }

  function renderArrayPage(wrap, spec, extraFields, again) {
    const origItems = getPath(CFG.doc, spec.path) || [];
    const items = clone(origItems).map((it, i) => ({ ...it, _orig: i }));
    const extraEditors = extraFields.map((f) => fieldEditor(f, () => getPath(CFG.form, f.path), (v) => setPath(CFG.form, f.path, v), getPath(CFG.doc, f.path)));
    const list = h('div', { class: 'items' });

    function blank() {
      const o = {};
      spec.fields.forEach((f) => { if (f.type === 'secret') o[f.key] = { __secret: true, set: false }; else if (f.def !== undefined) o[f.key] = clone(f.def); });
      return o;
    }
    function draw() {
      list.replaceChildren(...items.map((it, i) => {
        const titleEl = h('span', { class: 'title', text: spec.itemTitle(it, i) });
        const grid = h('div', { class: 'grid' }, spec.fields.map((f) => {
          const ed = fieldEditor(f, () => it[f.key], (v) => { it[f.key] = v; titleEl.textContent = spec.itemTitle(it, i); },
            it._orig !== undefined ? (origItems[it._orig][f.key] ?? f.def) : undefined, { showPath: false });
          ed._item = it;
          return ed;
        }));
        return h('div', { class: 'item' },
          h('div', { class: 'item-head' }, h('div', {}, titleEl, it._orig === undefined ? h('span', { class: 'tag blue', text: '新增' }) : null),
            h('div', { class: 'actions' },
              h('button', { class: 'btn small', type: 'button', disabled: i === 0 ? 'disabled' : null, onclick: () => { [items[i - 1], items[i]] = [items[i], items[i - 1]]; draw(); } }, '↑'),
              h('button', { class: 'btn small', type: 'button', disabled: i === items.length - 1 ? 'disabled' : null, onclick: () => { [items[i + 1], items[i]] = [items[i], items[i + 1]]; draw(); } }, '↓'),
              h('button', { class: 'btn small danger', type: 'button', onclick: async () => {
                if (await confirmBox('删除', `删除「${spec.itemTitle(it, i)}」？保存后生效。`, '删除', true)) { items.splice(i, 1); draw(); }
              } }, '删除'))),
          grid);
      }));
    }
    draw();

    const card = h('div', { class: 'card' }, h('h2', {}, spec.title, effectTag(spec.effect)), h('p', { class: 'help', text: spec.intro }));
    if (extraEditors.length) card.append(h('div', { class: 'grid' }, extraEditors), h('h3', { text: '接收器' }));
    card.append(list, h('div', { class: 'mt' }, h('button', { class: 'btn', type: 'button', onclick: () => { items.push(blank()); draw(); } }, '+ 添加')));
    if (spec === S.arrays.receiver) card.append(notifyTestRow('webhook'));
    wrap.append(card);

    const saveBtn = h('button', { class: 'btn primary', type: 'button', onclick: async () => {
      // validation
      let bad = '';
      const keyField = spec.fields[0].type === 'text' && spec.fields[0].required ? spec.fields[0].key : null;
      const seen = new Set();
      items.forEach((it, i) => {
        for (const f of spec.fields) {
          const v = it[f.key];
          if (f.required) {
            if (f.type === 'secret' ? !(v && (v.replace || (v.set && !v.clear))) : !String(v ?? '').trim()) bad = bad || `第 ${i + 1} 项：${f.label} 不能为空`;
          }
          const m = validateScalar(f, v);
          if (m) bad = bad || `第 ${i + 1} 项：${f.label} ${m}`;
        }
        if (keyField) {
          const k = String(it[keyField] || '').trim();
          if (seen.has(k)) bad = bad || `「${k}」重复`;
          seen.add(k);
        }
      });
      if (bad) { toast(bad, true); return; }
      const op = arrayOp(spec, items, origItems);
      const set = scalarOps(extraFields, null);
      saveBtn.disabled = true;
      await saveConfig(set, op ? [op] : [], again, extraFields);
      saveBtn.disabled = false;
    } }, '保存');
    wrap.append(h('div', { class: 'savebar' }, saveBtn, h('button', { class: 'btn', type: 'button', onclick: again }, '放弃修改'),
      h('span', { class: 'info', text: '保存后数量与顺序按此页面写回；未修改的项保留原有注释与口令。' })));
  }

  // ------------------------------------------------------------------ account
  async function pageAccount() {
    const s = await api('GET', 'session');
    const wrap = h('div');
    shell('账户与安全', wrap);
    const cur = h('input', { type: 'password', autocomplete: 'current-password' });
    const n1 = h('input', { type: 'password', autocomplete: 'new-password' });
    const n2 = h('input', { type: 'password', autocomplete: 'new-password' });
    const err = h('div', { class: 'err-text' });
    const btn = h('button', { class: 'btn primary', type: 'submit' }, '修改密码');
    const form = h('form', { onsubmit: async (e) => {
      e.preventDefault();
      err.textContent = '';
      if (n1.value !== n2.value) { err.textContent = '两次输入的新密码不一致'; return; }
      if (n1.value.length < 8) { err.textContent = '新密码至少 8 位'; return; }
      btn.disabled = true;
      try {
        await api('POST', 'password', { current: cur.value, new: n1.value, confirm: n2.value });
        csrf = null;
        me = null;
        renderLogin('密码已修改，所有会话已失效，请用新密码登录');
      } catch (ex) { err.textContent = ex.message; } finally { btn.disabled = false; }
    } },
    h('div', { class: 'grid' },
      h('div', { class: 'field' }, h('label', { class: 'lbl', text: '当前密码' }), cur),
      h('div', { class: 'field' }, h('label', { class: 'lbl', text: '新密码（至少 8 位）' }), n1),
      h('div', { class: 'field' }, h('label', { class: 'lbl', text: '再次输入新密码' }), n2)),
    err, btn);

    wrap.replaceChildren(
      s.initial_password_pending ? h('div', { class: 'banner warn', text: '你正在使用系统生成的初始密码，请立即修改。修改后服务器上的 admin_initial_password.txt 会被删除。' }) : null,
      h('div', { class: 'card' }, h('h2', { text: '修改管理员密码' }),
        h('p', { class: 'help', text: '修改成功后旧密码立即失效，所有已登录会话（包括当前会话）和 API 令牌都会被注销。' }), form),
      h('div', { class: 'card' }, h('h2', { text: '会话密钥' }),
        h('p', { class: 'help', text: '轮换 jwt_secret 会让所有已登录会话与 /api/admin 令牌失效，需要重新登录。怀疑会话泄露时使用。' }),
        h('button', { class: 'btn danger', type: 'button', onclick: async () => {
          if (!(await confirmBox('轮换会话密钥', '所有管理员（包括你）都需要重新登录。继续？', '轮换', true))) return;
          try { await api('POST', 'secret/rotate', {}); csrf = null; me = null; renderLogin('会话密钥已轮换，请重新登录'); } catch (e) { fail(e); }
        } }, '轮换会话密钥')),
      h('div', { class: 'card' }, h('h2', { text: '信息' }),
        h('dl', { class: 'kv' },
          h('dt', { text: '当前用户' }), h('dd', { text: s.user }),
          h('dt', { text: '活动会话数' }), h('dd', { text: s.active_sessions }),
          h('dt', { text: '服务端版本' }), h('dd', { class: 'mono', text: s.version }),
          h('dt', { text: '配置文件' }), h('dd', { class: 'mono', text: s.config_path })),
        h('div', { class: 'mt' }, h('button', { class: 'btn', type: 'button', onclick: logout }, '退出登录'))));
  }

  route();
})();
