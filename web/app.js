/* Terraform Architecture web view.
 * Receives the graph model from the plugin with openidea.postMessage and draws
 * an interactive module-grouped dependency graph (plus a list view and details
 * panel). No external dependencies, no network.
 */
(function () {
  'use strict';

  var SVG_NS = 'http://www.w3.org/2000/svg';
  var CARD_W = 236;
  var CARD_H = 54;
  var GAP_X = 14;
  var GAP_Y = 12;
  var BOX_PAD = 16;
  var BOX_HEADER = 38;
  var BOX_BOTTOM = 16;
  var BOX_GAP = 30;
  var BOX_START = 36;
  var SHELF_WIDTH = 1440;
  var SHELF_GAP = 30;

  var ACTION_ORDER = ['create', 'update', 'replace', 'delete', 'read', 'noop'];
  var ACTION_COLOR = {
    create: 'var(--tf-added)',
    update: 'var(--tf-modified)',
    delete: 'var(--tf-deleted)',
    replace: 'var(--tf-accent)',
    read: 'var(--tf-info)',
    noop: 'var(--tf-fg-muted)'
  };

  var I18N = {
    en: {
      title: 'Terraform Architecture',
      filterPlaceholder: 'Filter resources',
      filterAria: 'Filter resources',
      viewMode: 'View mode',
      graph: 'Graph',
      list: 'List',
      reload: 'Reload plan',
      plan: 'Plan & Visualize',
      planning: 'Planning…',
      runPlan: 'Plan & Visualize',
      fit: 'Fit',
      hint: 'Drag to pan · Scroll to zoom · Click a resource for details',
      zoomIn: 'Zoom in',
      zoomOut: 'Zoom out',
      fitTitle: 'Fit to view',
      'action.create': 'Create',
      'action.update': 'Update',
      'action.delete': 'Delete',
      'action.replace': 'Replace',
      'action.read': 'Read',
      'action.noop': 'No change',
      'short.create': 'CREATE',
      'short.update': 'UPDATE',
      'short.delete': 'DELETE',
      'short.replace': 'REPLACE',
      'short.read': 'READ',
      'short.noop': 'NOOP',
      thAction: 'Action',
      thAddress: 'Address',
      thType: 'Type',
      thModule: 'Module',
      thProvider: 'Provider',
      emptyTitle: 'No plan to visualize yet',
      emptyBody: 'Plan first, then inspect resources, modules and dependencies here. The plan is saved to {file}.',
      emptyFiltered: 'No resources match',
      emptyFilteredBody: 'Adjust the search or enable an action filter to see resources again.',
      statusIdle: 'No plan loaded',
      statusPlanning: 'Running terraform plan in the terminal…',
      statusParsing: 'Reading the saved plan…',
      statusError: 'Error',
      resourcesOne: '1 resource',
      resources: '{n} resources',
      modulesOne: '1 module',
      modules: '{n} modules',
      providersOne: '1 provider',
      providers: '{n} providers',
      statusChanged: '{n} to change',
      metaEmpty: 'No plan loaded',
      meta: 'Terraform {version} · {time}',
      metaNoVersion: 'Terraform · {time}',
      overview: 'Overview',
      statResources: 'Resources',
      statModules: 'Modules',
      statProviders: 'Providers',
      statChanged: 'Changed',
      overviewHint: 'Select a resource to inspect its changes and dependencies.',
      detailsTitle: 'Details',
      detailsEmpty: 'Run a plan to inspect resource details.',
      changes: 'Changes',
      noChanges: 'No changes in this plan.',
      moreAttrs: '+{n} more attributes',
      knownAfterApply: '(known after apply)',
      none: '—',
      dependsOn: 'Depends on',
      usedBy: 'Used by',
      openEditor: 'Open in editor',
      close: 'Close details',
      planFile: 'Plan file',
      generated: 'Generated',
      rootModule: 'root',
      truncated: 'Showing {shown} of {total} resources.',
      toggleHint: 'Click to show or hide “{action}” resources',
      noResources: 'No resources in this plan',
      noChangesShort: 'No changes to apply',
      address: 'Address',
      type: 'Type',
      provider: 'Provider',
      module: 'Module',
      mode: 'Mode',
      source: 'Source',
      resourceMode: 'managed',
      dataMode: 'data',
      providerSource: 'Provider source'
    },
    zh: {
      title: 'Terraform 架构',
      filterPlaceholder: '筛选资源',
      filterAria: '筛选资源',
      viewMode: '视图',
      graph: '架构图',
      list: '列表',
      reload: '重新读取计划',
      plan: '生成计划并可视化',
      planning: '正在生成计划…',
      runPlan: '生成计划并可视化',
      fit: '适应',
      hint: '拖动平移 · 滚轮缩放 · 点击资源查看详情',
      zoomIn: '放大',
      zoomOut: '缩小',
      fitTitle: '适应窗口',
      'action.create': '创建',
      'action.update': '更新',
      'action.delete': '删除',
      'action.replace': '替换',
      'action.read': '读取',
      'action.noop': '无变更',
      'short.create': '创建',
      'short.update': '更新',
      'short.delete': '删除',
      'short.replace': '替换',
      'short.read': '读取',
      'short.noop': '无变更',
      thAction: '操作',
      thAddress: '地址',
      thType: '类型',
      thModule: '模块',
      thProvider: '提供商',
      emptyTitle: '还没有可可视化的计划',
      emptyBody: '先运行一次计划，再在这里查看资源、模块与依赖关系。计划文件保存为 {file}。',
      emptyFiltered: '没有匹配的资源',
      emptyFilteredBody: '调整搜索条件或打开某个操作筛选后重试。',
      statusIdle: '未加载计划',
      statusPlanning: '正在终端中运行 terraform plan…',
      statusParsing: '正在读取已保存的计划…',
      statusError: '错误',
      resourcesOne: '1 个资源',
      resources: '{n} 个资源',
      modulesOne: '1 个模块',
      modules: '{n} 个模块',
      providersOne: '1 个提供商',
      providers: '{n} 个提供商',
      statusChanged: '{n} 项待变更',
      metaEmpty: '尚未加载计划',
      meta: 'Terraform {version} · {time}',
      metaNoVersion: 'Terraform · {time}',
      overview: '概览',
      statResources: '资源',
      statModules: '模块',
      statProviders: '提供商',
      statChanged: '变更',
      overviewHint: '选择一个资源以查看变更和依赖关系。',
      detailsTitle: '详情',
      detailsEmpty: '生成计划后可在这里查看资源详情。',
      changes: '变更',
      noChanges: '此计划没有变更。',
      moreAttrs: '另有 {n} 个属性未显示',
      knownAfterApply: '（应用后可知）',
      none: '—',
      dependsOn: '依赖',
      usedBy: '被依赖',
      openEditor: '在编辑器中打开',
      close: '关闭详情',
      planFile: '计划文件',
      generated: '生成时间',
      rootModule: '根模块',
      truncated: '仅显示前 {shown} 个资源，共 {total} 个。',
      toggleHint: '点击显示或隐藏“{action}”资源',
      noResources: '此计划中没有资源',
      noChangesShort: '没有需要应用的变更',
      address: '地址',
      type: '类型',
      provider: '提供商',
      module: '模块',
      mode: '模式',
      source: '来源',
      resourceMode: '托管资源',
      dataMode: '数据源',
      providerSource: '提供商来源'
    }
  };

  var state = {
    locale: 'en',
    lang: 'en',
    model: null,
    status: 'idle',
    statusMessage: '',
    selected: null,
    hover: null,
    mode: 'graph',
    query: '',
    filters: {},
    view: { tx: 0, ty: 0, k: 1 },
    layout: null,
    dom: null,
    needsFit: false
  };
  ACTION_ORDER.forEach(function (a) {
    state.filters[a] = true;
  });

  var els = {};
  var drag = null;
  var measureCanvas = null;

  function $(id) {
    return document.getElementById(id);
  }

  function t(key, vars) {
    var dict = I18N[state.lang] || I18N.en;
    var text = Object.prototype.hasOwnProperty.call(dict, key) ? dict[key] : (I18N.en[key] || key);
    if (vars) {
      Object.keys(vars).forEach(function (name) {
        text = text.split('{' + name + '}').join(String(vars[name]));
      });
    }
    return text;
  }

  function countLabel(count, oneKey, manyKey) {
    return count === 1 ? t(oneKey) : t(manyKey, { n: count });
  }

  function clamp(value, min, max) {
    return Math.max(min, Math.min(max, value));
  }

  function round(value) {
    return Math.round(value * 100) / 100;
  }

  function make(tag, attrs, text) {
    var node = document.createElement(tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) {
        if (key === 'class') node.className = attrs[key];
        else if (key === 'text') node.textContent = attrs[key];
        else if (key === 'dataset') {
          Object.keys(attrs[key]).forEach(function (d) { node.dataset[d] = attrs[key][d]; });
        } else if (attrs[key] !== null && attrs[key] !== undefined) {
          node.setAttribute(key, attrs[key]);
        }
      });
    }
    if (text !== undefined) node.textContent = text;
    return node;
  }

  function svgEl(tag, attrs) {
    var node = document.createElementNS(SVG_NS, tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) {
        if (attrs[key] !== null && attrs[key] !== undefined) node.setAttribute(key, attrs[key]);
      });
    }
    return node;
  }

  function textWidth(text, font) {
    if (!measureCanvas) {
      measureCanvas = document.createElement('canvas').getContext('2d');
    }
    measureCanvas.font = font;
    return measureCanvas.measureText(text).width;
  }

  function fitText(text, maxWidth, font) {
    text = String(text === null || text === undefined ? '' : text);
    if (maxWidth <= 0) return '';
    if (textWidth(text, font) <= maxWidth) return text;
    var chars = Array.from(text);
    var low = 0;
    var high = chars.length;
    while (low < high) {
      var mid = Math.ceil((low + high) / 2);
      if (textWidth(chars.slice(0, mid).join('') + '…', font) <= maxWidth) low = mid;
      else high = mid - 1;
    }
    return chars.slice(0, low).join('') + '…';
  }

  function send(message) {
    try {
      if (window.openidea && typeof window.openidea.postMessage === 'function') {
        window.openidea.postMessage(JSON.stringify(message));
      }
    } catch (error) {
      /* the host may have gone away */
    }
  }

  function isBusy() {
    return state.status === 'planning' || state.status === 'parsing';
  }

  function setLocale(locale) {
    state.locale = locale || 'en';
    state.lang = String(state.locale).toLowerCase().indexOf('zh') === 0 ? 'zh' : 'en';
  }

  function formatTime(seconds) {
    if (!seconds) return '—';
    try {
      return new Date(seconds * 1000).toLocaleString(state.lang === 'zh' ? 'zh-CN' : undefined, {
        month: 'short',
        day: 'numeric',
        hour: '2-digit',
        minute: '2-digit'
      });
    } catch (error) {
      return new Date(seconds * 1000).toLocaleString();
    }
  }

  // ---------------------------------------------------------------- model helpers

  function modelNodes() {
    return state.model && Array.isArray(state.model.nodes) ? state.model.nodes : [];
  }

  function nodeMap() {
    var map = new Map();
    modelNodes().forEach(function (node) {
      map.set(node.address, node);
    });
    return map;
  }

  function displayName(node) {
    var name = node.name;
    if (node.index !== undefined && node.index !== null) {
      if (typeof node.index === 'string') name += '["' + node.index + '"]';
      else name += '[' + node.index + ']';
    }
    return (node.mode === 'data' ? 'data.' : '') + name;
  }

  function moduleLabel(moduleId) {
    if (!moduleId || moduleId === 'root') return t('rootModule');
    var modules = state.model && state.model.modules ? state.model.modules : [];
    for (var i = 0; i < modules.length; i++) {
      if (modules[i].id === moduleId) return modules[i].label || moduleId;
    }
    return moduleId;
  }

  function visibleNodes() {
    if (!state.model) return [];
    var query = state.query.trim().toLowerCase();
    return modelNodes().filter(function (node) {
      if (state.filters[node.action] === false) return false;
      if (!query) return true;
      var haystack = [node.address, node.type || node.resource_type, node.name, node.provider, node.providerSource, node.module];
      for (var i = 0; i < haystack.length; i++) {
        if (String(haystack[i] || '').toLowerCase().indexOf(query) !== -1) return true;
      }
      return false;
    });
  }

  function providerInitials(name) {
    var clean = String(name || '').replace(/[^a-zA-Z0-9]/g, '');
    if (!clean) return '?';
    if (clean.toLowerCase() === 'terraform') return 'TF';
    return clean.slice(0, 2).toUpperCase();
  }

  function providerColor(name) {
    var text = String(name || 'unknown');
    var hash = 0;
    for (var i = 0; i < text.length; i++) {
      hash = (hash * 31 + text.charCodeAt(i)) >>> 0;
    }
    return 'hsl(' + (hash % 360) + ', 42%, 44%)';
  }

  // ---------------------------------------------------------------- static chrome

  function setText(id, text) {
    var node = $(id);
    if (node) node.textContent = text;
  }

  function applyStaticText() {
    document.documentElement.lang = state.lang === 'zh' ? 'zh-CN' : 'en';
    document.title = t('title');
    setText('title', t('title'));
    els.search.placeholder = t('filterPlaceholder');
    els.search.setAttribute('aria-label', t('filterAria'));
    var segmented = document.querySelector('.segmented');
    if (segmented) segmented.setAttribute('aria-label', t('viewMode'));
    setText('tab-graph', t('graph'));
    setText('tab-list', t('list'));
    setText('btn-reload', t('reload'));
    setText('btn-plan-label', isBusy() ? t('planning') : t('plan'));
    setText('empty-plan', t('runPlan'));
    setText('th-action', t('thAction'));
    setText('th-address', t('thAddress'));
    setText('th-type', t('thType'));
    setText('th-module', t('thModule'));
    setText('th-provider', t('thProvider'));
    setText('hint', t('hint'));
    setText('zoom-fit', t('fit'));
    els.zoomIn.setAttribute('aria-label', t('zoomIn'));
    els.zoomIn.title = t('zoomIn');
    els.zoomOut.setAttribute('aria-label', t('zoomOut'));
    els.zoomOut.title = t('zoomOut');
    els.zoomFit.title = t('fitTitle');
    els.graph.setAttribute('aria-label', t('title'));
  }

  function renderMeta() {
    if (!state.model) {
      els.meta.textContent = t('metaEmpty');
      return;
    }
    var time = formatTime(state.model.generatedAt);
    els.meta.textContent = state.model.terraformVersion
      ? t('meta', { version: state.model.terraformVersion, time: time })
      : t('metaNoVersion', { time: time });
  }

  function renderSummary() {
    var summary = els.summary;
    summary.textContent = '';
    if (!state.model) return;
    var counts = state.model.summary || {};
    var shown = 0;
    ACTION_ORDER.forEach(function (action) {
      var count = counts[action] || 0;
      if (!count) return;
      shown++;
      var chip = make('button', { type: 'button', class: 'chip', title: t('toggleHint', { action: t('action.' + action) }) });
      chip.setAttribute('aria-pressed', state.filters[action] === false ? 'false' : 'true');
      chip.style.setProperty('--chip-color', ACTION_COLOR[action]);
      chip.appendChild(make('span', { class: 'dot', 'aria-hidden': 'true' }));
      chip.appendChild(make('span', {}, t('action.' + action)));
      chip.appendChild(make('span', { class: 'count' }, String(count)));
      chip.addEventListener('click', function () {
        state.filters[action] = state.filters[action] === false;
        chip.setAttribute('aria-pressed', state.filters[action] ? 'true' : 'false');
        refreshContent();
      });
      summary.appendChild(chip);
    });
    if (!shown) {
      summary.appendChild(make('span', { class: 'chip-note' }, t('noResources')));
    } else if (state.model.hasChanges === false) {
      summary.appendChild(make('span', { class: 'chip-note' }, t('noChangesShort')));
    }
  }

  function renderPlanButton() {
    var busy = isBusy();
    els.btnPlan.classList.toggle('is-busy', busy);
    els.btnPlan.disabled = busy;
    els.btnPlanLabel.textContent = busy ? t('planning') : t('plan');
    els.btnReload.disabled = busy;
    els.progress.hidden = !busy;
    if (els.emptyPlan) els.emptyPlan.disabled = busy;
  }

  function renderStatusBar() {
    var className = 'statusbar';
    var text = '';
    var right = '';
    if (state.status === 'planning') {
      text = t('statusPlanning');
    } else if (state.status === 'parsing') {
      text = t('statusParsing');
    } else if (state.status === 'error') {
      className += ' error';
      text = state.statusMessage || t('statusError');
    } else if (state.model) {
      var summary = state.model.summary || {};
      var changed = (summary.create || 0) + (summary.update || 0) + (summary.delete || 0) + (summary.replace || 0);
      text = [
        countLabel(state.model.nodes ? state.model.nodes.length : 0, 'resourcesOne', 'resources'),
        countLabel(state.model.modules ? state.model.modules.length : 0, 'modulesOne', 'modules'),
        countLabel(state.model.providers ? state.model.providers.length : 0, 'providersOne', 'providers')
      ].join(' · ');
      right = t('statusChanged', { n: changed });
    } else {
      text = t('statusIdle');
    }
    els.statusbar.className = className;
    els.statusText.textContent = text;
    els.statusRight.textContent = right;
  }

  // ---------------------------------------------------------------- layout

  function orderByDependencies(nodes, edges) {
    // Stable topological order for the visible subgraph: dependencies come
    // before dependents so edges mostly flow forward inside each module box.
    var index = new Map();
    nodes.forEach(function (node, i) { index.set(node.address, i); });
    var incoming = new Map();
    var outgoing = new Map();
    nodes.forEach(function (node) { incoming.set(node.address, 0); outgoing.set(node.address, []); });
    edges.forEach(function (edge) {
      if (!index.has(edge.from) || !index.has(edge.to) || edge.from === edge.to) return;
      outgoing.get(edge.from).push(edge.to);
      incoming.set(edge.to, incoming.get(edge.to) + 1);
    });
    var ready = [];
    nodes.forEach(function (node) { if (incoming.get(node.address) === 0) ready.push(node.address); });
    var sorted = [];
    var seen = new Set();
    while (sorted.length < nodes.length) {
      if (ready.length === 0) {
        // Cycle: continue with the first unseen node in plan order.
        for (var i = 0; i < nodes.length; i++) {
          if (!seen.has(nodes[i].address)) { ready.push(nodes[i].address); break; }
        }
      }
      ready.sort(function (a, b) { return index.get(a) - index.get(b); });
      var current = ready.shift();
      if (seen.has(current)) continue;
      seen.add(current);
      sorted.push(current);
      (outgoing.get(current) || []).forEach(function (next) {
        incoming.set(next, incoming.get(next) - 1);
        if (incoming.get(next) === 0 && !seen.has(next)) ready.push(next);
      });
    }
    return sorted;
  }

  function computeLayout(nodes) {
    var model = state.model;
    var visibleEdges = (model.edges || []).filter(function (edge) {
      return edge.from !== edge.to;
    });
    var ordered = orderByDependencies(nodes, visibleEdges);
    var rank = new Map();
    ordered.forEach(function (address, i) { rank.set(address, i); });
    var groups = new Map();
    var order = [];
    var modules = model.modules || [];
    modules.forEach(function (mod) {
      if (!groups.has(mod.id)) {
        groups.set(mod.id, []);
        order.push(mod.id);
      }
    });
    nodes.forEach(function (node) {
      var id = node.module || 'root';
      if (!groups.has(id)) {
        groups.set(id, []);
        order.push(id);
      }
      groups.get(id).push(node);
    });
    order = order.filter(function (id) {
      return groups.get(id) && groups.get(id).length > 0;
    });

    var boxes = [];
    order.forEach(function (id) {
      var members = groups.get(id).slice().sort(function (a, b) {
        return (rank.get(a.address) || 0) - (rank.get(b.address) || 0);
      });
      groups.set(id, members);
      var count = members.length;
      var cols = Math.min(3, Math.max(1, Math.ceil(Math.sqrt(count))));
      var rows = Math.ceil(count / cols);
      var width = BOX_PAD * 2 + cols * CARD_W + (cols - 1) * GAP_X;
      var height = BOX_HEADER + rows * CARD_H + (rows - 1) * GAP_Y + BOX_BOTTOM;
      boxes.push({
        id: id,
        nodes: members,
        cols: cols,
        w: width,
        h: height,
        x: 0,
        y: 0,
        label: moduleLabel(id)
      });
    });

    var x = BOX_START;
    var y = BOX_START;
    var rowHeight = 0;
    var rowUsed = 0;
    var maxRight = 0;
    var maxBottom = 0;
    boxes.forEach(function (box) {
      if (rowUsed > 0 && x + box.w > BOX_START + SHELF_WIDTH) {
        x = BOX_START;
        y += rowHeight + SHELF_GAP;
        rowHeight = 0;
        rowUsed = 0;
      }
      box.x = x;
      box.y = y;
      x += box.w + BOX_GAP;
      rowUsed++;
      rowHeight = Math.max(rowHeight, box.h);
      maxRight = Math.max(maxRight, box.x + box.w);
      maxBottom = Math.max(maxBottom, box.y + box.h);
    });

    var positions = new Map();
    boxes.forEach(function (box) {
      box.nodes.forEach(function (node, index) {
        var col = index % box.cols;
        var row = Math.floor(index / box.cols);
        positions.set(node.address, {
          node: node,
          x: box.x + BOX_PAD + col * (CARD_W + GAP_X),
          y: box.y + BOX_HEADER + row * (CARD_H + GAP_Y),
          w: CARD_W,
          h: CARD_H
        });
      });
    });
    var edges = (model.edges || []).filter(function (edge) {
      return positions.has(edge.from) && positions.has(edge.to) && edge.from !== edge.to;
    });
    return {
      boxes: boxes,
      pos: positions,
      edges: edges,
      width: maxRight + BOX_START,
      height: maxBottom + BOX_START
    };
  }

  function edgeGeometry(from, to) {
    var ax = from.x + from.w / 2;
    var ay = from.y + from.h / 2;
    var bx = to.x + to.w / 2;
    var by = to.y + to.h / 2;
    var dx = bx - ax;
    var dy = by - ay;
    var x1, y1, x2, y2, c1x, c1y, c2x, c2y, offset;
    if (Math.abs(dx) >= Math.abs(dy) * 0.85) {
      if (dx >= 0) {
        x1 = from.x + from.w;
        y1 = ay;
        x2 = to.x;
        y2 = by;
        offset = clamp(Math.abs(x2 - x1) * 0.5, 26, 110);
        c1x = x1 + offset;
        c1y = y1;
        c2x = x2 - offset;
        c2y = y2;
      } else {
        x1 = from.x;
        y1 = ay;
        x2 = to.x + to.w;
        y2 = by;
        offset = clamp(Math.abs(x2 - x1) * 0.5, 26, 110);
        c1x = x1 - offset;
        c1y = y1;
        c2x = x2 + offset;
        c2y = y2;
      }
    } else if (dy >= 0) {
      x1 = ax;
      y1 = from.y + from.h;
      x2 = bx;
      y2 = to.y;
      offset = clamp(Math.abs(y2 - y1) * 0.5, 22, 90);
      c1x = x1;
      c1y = y1 + offset;
      c2x = x2;
      c2y = y2 - offset;
    } else {
      x1 = ax;
      y1 = from.y;
      x2 = bx;
      y2 = to.y + to.h;
      offset = clamp(Math.abs(y2 - y1) * 0.5, 22, 90);
      c1x = x1;
      c1y = y1 - offset;
      c2x = x2;
      c2y = y2 + offset;
    }
    var d = 'M' + round(x1) + ' ' + round(y1) + ' C' + round(c1x) + ' ' + round(c1y) + ' ' + round(c2x) + ' ' + round(c2y) + ' ' + round(x2) + ' ' + round(y2);
    var angle = Math.atan2(y2 - c2y, x2 - c2x);
    var length = 7.5;
    var half = 3.6;
    var baseX = x2 - Math.cos(angle) * length;
    var baseY = y2 - Math.sin(angle) * length;
    var px = -Math.sin(angle) * half;
    var py = Math.cos(angle) * half;
    var points = [x2, y2, baseX + px, baseY + py, baseX - px, baseY - py].map(round).join(' ');
    return { d: d, points: points };
  }

  function drawNode(pos) {
    var node = pos.node;
    var group = svgEl('g', {
      class: 'node action-' + node.action + (state.selected === node.address ? ' selected' : ''),
      transform: 'translate(' + round(pos.x) + ' ' + round(pos.y) + ')',
      'data-address': node.address,
      tabindex: '0',
      role: 'button',
      'aria-label': t('action.' + node.action) + ': ' + node.address
    });
    var title = svgEl('title');
    title.textContent = node.address;
    group.appendChild(title);
    group.appendChild(svgEl('rect', { class: 'node-bg', x: 0, y: 0, width: CARD_W, height: CARD_H, rx: 8 }));
    group.appendChild(svgEl('rect', { class: 'node-bar', x: 0, y: 9, width: 3.5, height: CARD_H - 18, rx: 1.75 }));
    group.appendChild(svgEl('circle', { cx: 27, cy: CARD_H / 2, r: 12.5, fill: providerColor(node.provider) }));
    var initials = svgEl('text', {
      class: 'node-provider-text',
      x: 27,
      y: CARD_H / 2 + 0.5,
      'text-anchor': 'middle',
      'dominant-baseline': 'central'
    });
    initials.textContent = providerInitials(node.provider);
    group.appendChild(initials);

    var actionLabel = t('short.' + node.action).toUpperCase();
    var actionWidth = Math.min(textWidth(actionLabel, '700 9px sans-serif'), 82);
    var actionText = svgEl('text', { class: 'node-action', x: CARD_W - 10, y: 20, 'text-anchor': 'end' });
    actionText.textContent = fitText(actionLabel, 82, '700 9px sans-serif');
    group.appendChild(actionText);

    var titleX = 48;
    var titleMax = CARD_W - titleX - 12 - actionWidth - 6;
    var titleText = svgEl('text', { class: 'node-title', x: titleX, y: 23 });
    titleText.textContent = fitText(displayName(node), titleMax, '600 12.5px sans-serif');
    group.appendChild(titleText);

    var subText = svgEl('text', { class: 'node-sub', x: titleX, y: 39 });
    subText.textContent = fitText((node.type || '') + ' · ' + (node.provider || ''), CARD_W - titleX - 12, '10px monospace');
    group.appendChild(subText);

    group.addEventListener('click', function (event) {
      event.stopPropagation();
      selectNode(node.address);
    });
    group.addEventListener('dblclick', function (event) {
      event.stopPropagation();
      openNode(node);
    });
    group.addEventListener('keydown', function (event) {
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        selectNode(node.address);
      }
    });
    group.addEventListener('pointerenter', function () {
      setHover(node.address);
    });
    group.addEventListener('pointerleave', function () {
      setHover(null);
    });
    group.addEventListener('focus', function () {
      setHover(node.address);
    });
    group.addEventListener('blur', function () {
      setHover(null);
    });
    return group;
  }

  function renderGraph(visible) {
    var viewport = els.viewport;
    viewport.textContent = '';
    state.dom = { nodes: new Map(), edges: [] };
    state.layout = null;
    state.hover = null;
    els.graph.classList.remove('has-hover');
    var nodes = visible || visibleNodes();
    if (!state.model || nodes.length === 0) return;

    var layout = computeLayout(nodes);
    state.layout = layout;
    var boxLayer = svgEl('g', { class: 'boxes' });
    var edgeLayer = svgEl('g', { class: 'edges' });
    var nodeLayer = svgEl('g', { class: 'nodes' });

    layout.boxes.forEach(function (box) {
      boxLayer.appendChild(svgEl('rect', { class: 'module-box', x: round(box.x), y: round(box.y), width: round(box.w), height: round(box.h), rx: 12 }));
      var countText = countLabel(box.nodes.length, 'resourcesOne', 'resources');
      var countWidth = textWidth(countText, '10.5px sans-serif');
      var label = svgEl('text', { class: 'module-title', x: round(box.x + BOX_PAD), y: round(box.y + 24) });
      label.textContent = fitText(box.label, box.w - BOX_PAD * 2 - countWidth - 12, '600 11.5px monospace');
      var count = svgEl('text', { class: 'module-count', x: round(box.x + box.w - BOX_PAD), y: round(box.y + 24), 'text-anchor': 'end' });
      count.textContent = countText;
      boxLayer.appendChild(label);
      boxLayer.appendChild(count);
    });

    layout.edges.forEach(function (edge) {
      var from = layout.pos.get(edge.from);
      var to = layout.pos.get(edge.to);
      if (!from || !to) return;
      var geometry = edgeGeometry(from, to);
      var group = svgEl('g', { class: 'edge-group', 'data-from': edge.from, 'data-to': edge.to });
      var path = svgEl('path', { class: 'edge', d: geometry.d });
      var arrow = svgEl('polygon', { class: 'arrow', points: geometry.points });
      group.appendChild(path);
      group.appendChild(arrow);
      edgeLayer.appendChild(group);
      state.dom.edges.push({ g: group, from: edge.from, to: edge.to });
    });

    layout.pos.forEach(function (pos) {
      var group = drawNode(pos);
      nodeLayer.appendChild(group);
      state.dom.nodes.set(pos.node.address, group);
    });

    viewport.appendChild(boxLayer);
    viewport.appendChild(edgeLayer);
    viewport.appendChild(nodeLayer);

    applyTransform();
    updateSelectionClasses();
    if (state.needsFit && state.mode === 'graph') {
      if (fitGraph()) state.needsFit = false;
    }
  }

  function renderList(visible) {
    els.listBody.textContent = '';
    if (!state.model) return;
    var nodes = visible || visibleNodes();
    var fragment = document.createDocumentFragment();
    nodes.forEach(function (node) {
      var row = document.createElement('tr');
      row.tabIndex = 0;
      row.dataset.address = node.address;
      if (node.address === state.selected) row.classList.add('selected');

      var actionCell = document.createElement('td');
      var actionWrap = make('span', { class: 'cell-action action-' + node.action });
      actionWrap.appendChild(make('span', { class: 'dot', 'aria-hidden': 'true' }));
      actionWrap.appendChild(make('span', {}, t('action.' + node.action)));
      actionCell.appendChild(actionWrap);
      row.appendChild(actionCell);

      var addressCell = document.createElement('td');
      addressCell.appendChild(make('code', {}, node.address));
      row.appendChild(addressCell);

      var typeCell = document.createElement('td');
      typeCell.appendChild(make('code', {}, node.type || ''));
      row.appendChild(typeCell);

      var moduleCell = document.createElement('td');
      moduleCell.textContent = moduleLabel(node.module);
      row.appendChild(moduleCell);

      var providerCell = document.createElement('td');
      providerCell.textContent = node.provider || '';
      row.appendChild(providerCell);

      row.addEventListener('click', function () { selectNode(node.address); });
      row.addEventListener('dblclick', function () { openNode(node); });
      row.addEventListener('keydown', function (event) {
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault();
          selectNode(node.address);
        }
      });
      fragment.appendChild(row);
    });
    els.listBody.appendChild(fragment);
  }

  // ---------------------------------------------------------------- details

  function renderOverview() {
    var root = els.detailsDefault;
    root.textContent = '';
    if (!state.model) {
      root.appendChild(make('h2', {}, t('detailsTitle')));
      root.appendChild(make('p', {}, t('detailsEmpty')));
      return;
    }
    root.appendChild(make('h2', {}, t('overview')));
    var model = state.model;
    var summary = model.summary || {};
    var changed = (summary.create || 0) + (summary.update || 0) + (summary.delete || 0) + (summary.replace || 0);
    var stats = make('div', { class: 'stats' });
    function stat(label, value, highlight) {
      var box = make('div', { class: 'stat' + (highlight ? ' changed' : '') });
      box.appendChild(make('div', { class: 'value' }, String(value)));
      box.appendChild(make('div', { class: 'label' }, label));
      stats.appendChild(box);
    }
    stat(t('statResources'), model.nodes.length, false);
    stat(t('statModules'), model.modules.length, false);
    stat(t('statProviders'), model.providers.length, false);
    stat(t('statChanged'), changed, true);
    root.appendChild(stats);

    var facts = make('dl', { class: 'overview-facts' });
    facts.appendChild(make('dt', {}, t('generated')));
    facts.appendChild(make('dd', {}, formatTime(model.generatedAt)));
    facts.appendChild(make('dt', {}, t('planFile')));
    var file = make('dd');
    file.appendChild(make('code', {}, model.planFile || ''));
    facts.appendChild(file);
    root.appendChild(facts);

    if (model.truncated) {
      root.appendChild(make('p', { class: 'muted-note' }, t('truncated', {
        shown: model.nodes.length,
        total: model.nodes.length + model.truncated
      })));
    }
    root.appendChild(make('p', { class: 'muted-note' }, t('overviewHint')));
  }

  function valueSpan(kind, text, extraClass) {
    var value = make('span', { class: 'attr-val ' + kind + (extraClass ? ' ' + extraClass : '') }, text);
    value.title = text;
    return value;
  }

  function renderDetails() {
    var node = null;
    if (state.model && state.selected) {
      var nodes = modelNodes();
      for (var i = 0; i < nodes.length; i++) {
        if (nodes[i].address === state.selected) {
          node = nodes[i];
          break;
        }
      }
    }
    if (!node) {
      els.detailsBody.hidden = true;
      els.detailsDefault.hidden = false;
      renderOverview();
      return;
    }
    els.detailsDefault.hidden = true;
    els.detailsBody.hidden = false;
    var body = els.detailsBody;
    body.textContent = '';

    var head = make('div', { class: 'details-head' });
    var headText = make('div', { class: 'head-text' });
    var badge = make('span', { class: 'badge action-' + node.action });
    badge.appendChild(make('span', { class: 'dot', 'aria-hidden': 'true' }));
    badge.appendChild(make('span', {}, t('action.' + node.action)));
    headText.appendChild(badge);
    headText.appendChild(make('div', { class: 'details-title' }, displayName(node)));
    head.appendChild(headText);
    var close = make('button', { type: 'button', class: 'icon-btn', 'aria-label': t('close'), title: t('close') }, '×');
    close.addEventListener('click', clearSelection);
    head.appendChild(close);
    body.appendChild(head);

    body.appendChild(make('code', { class: 'address' }, node.address));

    var facts = make('dl', { class: 'facts' });
    function fact(label, value) {
      facts.appendChild(make('dt', {}, label));
      var dd = make('dd');
      if (value instanceof Node) dd.appendChild(value);
      else dd.textContent = value;
      facts.appendChild(dd);
    }
    fact(t('type'), make('code', {}, node.type || ''));
    fact(t('provider'), node.provider || '');
    if (node.providerSource && node.providerSource !== node.provider) {
      fact(t('providerSource'), make('code', {}, node.providerSource));
    }
    fact(t('module'), make('code', {}, moduleLabel(node.module)));
    fact(t('mode'), node.mode === 'data' ? t('dataMode') : t('resourceMode'));
    if (node.file) {
      var source = make('code', {}, node.file + ':' + ((node.line || 0) + 1));
      fact(t('source'), source);
    }
    body.appendChild(facts);

    if (node.file) {
      var open = make('button', { type: 'button', class: 'btn open-btn' }, t('openEditor'));
      open.addEventListener('click', function () { openNode(node); });
      body.appendChild(open);
    }

    body.appendChild(make('h3', {}, t('changes')));
    if (!node.changed || node.changed.length === 0) {
      body.appendChild(make('p', { class: 'muted-note' }, t('noChanges')));
    } else {
      node.changed.forEach(function (change) {
        var item = make('div', { class: 'attr' });
        item.appendChild(make('div', { class: 'attr-name' }, change.name));
        var diff = make('div', { class: 'attr-diff' });
        var beforeText = change.before === null || change.before === undefined ? t('none') : String(change.before);
        diff.appendChild(valueSpan('before', beforeText, change.before === null || change.before === undefined ? 'none' : ''));
        diff.appendChild(make('span', { class: 'attr-arrow', 'aria-hidden': 'true' }, '→'));
        var afterClass = '';
        var afterText;
        if (change.unknown && (change.after === null || change.after === undefined)) {
          afterClass = 'unknown';
          afterText = t('knownAfterApply');
        } else if (change.after === null || change.after === undefined) {
          afterClass = 'none';
          afterText = t('none');
        } else {
          afterText = String(change.after);
        }
        diff.appendChild(valueSpan('after', afterText, afterClass));
        item.appendChild(diff);
        body.appendChild(item);
      });
      if (node.changedCount && node.changedCount > node.changed.length) {
        body.appendChild(make('p', { class: 'muted-note' }, t('moreAttrs', { n: node.changedCount - node.changed.length })));
      }
    }

    var dependsOn = [];
    var usedBy = [];
    if (state.model.edges) {
      state.model.edges.forEach(function (edge) {
        if (edge.to === node.address) dependsOn.push(edge.from);
        if (edge.from === node.address) usedBy.push(edge.to);
      });
    }
    dependsOn = Array.from(new Set(dependsOn)).sort();
    usedBy = Array.from(new Set(usedBy)).sort();
    if (dependsOn.length) body.appendChild(dependencySection(t('dependsOn'), dependsOn));
    if (usedBy.length) body.appendChild(dependencySection(t('usedBy'), usedBy));
  }

  function dependencySection(title, addresses) {
    var section = document.createDocumentFragment();
    section.appendChild(make('h3', {}, title));
    var list = make('div', { class: 'dep-list' });
    addresses.slice(0, 40).forEach(function (address) {
      var button = make('button', { type: 'button', class: 'dep-link', title: address }, address);
      button.addEventListener('click', function () { selectNode(address); });
      list.appendChild(button);
    });
    section.appendChild(list);
    return section;
  }

  // ---------------------------------------------------------------- overlay

  function renderOverlay(visible) {
    if (!state.model) {
      els.empty.hidden = false;
      els.emptyTitle.textContent = t('emptyTitle');
      var body = els.emptyBody;
      body.textContent = '';
      var parts = t('emptyBody').split('{file}');
      body.appendChild(document.createTextNode(parts[0]));
      body.appendChild(make('code', {}, '.openidea.tfplan'));
      body.appendChild(document.createTextNode(parts.slice(1).join('{file}')));
      els.emptyPlan.hidden = false;
      els.emptyPlan.disabled = isBusy();
      return;
    }
    var nodes = visible || visibleNodes();
    if (nodes.length === 0) {
      els.empty.hidden = false;
      els.emptyTitle.textContent = t('emptyFiltered');
      els.emptyBody.textContent = t('emptyFilteredBody');
      els.emptyPlan.hidden = true;
      return;
    }
    els.empty.hidden = true;
  }

  // ---------------------------------------------------------------- selection, hover, viewport

  function nodeByAddress(address) {
    var nodes = modelNodes();
    for (var i = 0; i < nodes.length; i++) {
      if (nodes[i].address === address) return nodes[i];
    }
    return null;
  }

  function selectNode(address) {
    if (!nodeByAddress(address)) return;
    state.selected = address;
    els.app.classList.add('has-selection');
    updateSelectionClasses();
    renderDetails();
  }

  function clearSelection() {
    state.selected = null;
    setHover(null);
    els.app.classList.remove('has-selection');
    renderDetails();
    updateSelectionClasses();
  }

  function updateEdgeClasses() {
    if (!state.dom) return;
    state.dom.edges.forEach(function (item) {
      var active = (state.hover && (item.from === state.hover || item.to === state.hover)) ||
        (state.selected && (item.from === state.selected || item.to === state.selected));
      item.g.classList.toggle('hot', !!active);
    });
  }

  function updateSelectionClasses() {
    if (state.dom) {
      state.dom.nodes.forEach(function (group, address) {
        group.classList.toggle('selected', address === state.selected);
      });
    }
    if (els.listBody) {
      var rows = els.listBody.querySelectorAll('tr');
      for (var i = 0; i < rows.length; i++) {
        rows[i].classList.toggle('selected', rows[i].getAttribute('data-address') === state.selected);
      }
    }
    updateEdgeClasses();
  }

  function setHover(address) {
    if (!state.dom) return;
    state.hover = address;
    if (!address) {
      els.graph.classList.remove('has-hover');
      state.dom.nodes.forEach(function (group) {
        group.classList.remove('hovered', 'related');
      });
      updateEdgeClasses();
      return;
    }
    if (!state.dom.nodes.has(address)) return;
    var related = new Set([address]);
    state.dom.edges.forEach(function (item) {
      if (item.from === address) related.add(item.to);
      if (item.to === address) related.add(item.from);
    });
    els.graph.classList.add('has-hover');
    state.dom.nodes.forEach(function (group, addr) {
      group.classList.toggle('hovered', addr === address);
      group.classList.toggle('related', addr !== address && related.has(addr));
    });
    updateEdgeClasses();
  }

  function openNode(node) {
    if (!node || !node.file) return;
    send({ op: 'open', file: node.file, line: node.line || 0 });
  }

  function applyTransform() {
    if (!els.viewport) return;
    els.viewport.setAttribute('transform', 'translate(' + round(state.view.tx) + ' ' + round(state.view.ty) + ') scale(' + state.view.k.toFixed(4) + ')');
  }

  function fitGraph() {
    if (!state.layout || !els.canvasWrap) return false;
    var width = els.canvasWrap.clientWidth;
    var height = els.canvasWrap.clientHeight;
    if (!width || !height) return false;
    var pad = 26;
    var layout = state.layout;
    var scale = Math.min((width - pad * 2) / layout.width, (height - pad * 2) / layout.height);
    scale = clamp(scale, 0.2, 1.15);
    state.view.k = scale;
    state.view.tx = (width - layout.width * scale) / 2;
    state.view.ty = (height - layout.height * scale) / 2;
    applyTransform();
    return true;
  }

  function zoomAt(px, py, factor) {
    var next = clamp(state.view.k * factor, 0.15, 3);
    if (next === state.view.k) return;
    state.view.tx = px - (px - state.view.tx) * (next / state.view.k);
    state.view.ty = py - (py - state.view.ty) * (next / state.view.k);
    state.view.k = next;
    applyTransform();
  }

  function zoomCenter(factor) {
    zoomAt(els.canvasWrap.clientWidth / 2, els.canvasWrap.clientHeight / 2, factor);
  }

  // ---------------------------------------------------------------- content refresh

  function refreshContent() {
    var visible = visibleNodes();
    renderGraph(visible);
    renderList(visible);
    renderDetails();
    renderOverlay(visible);
    renderStatusBar();
    renderPlanButton();
  }

  function renderAll() {
    applyStaticText();
    renderMeta();
    renderSummary();
    refreshContent();
  }

  function loadModel(model) {
    state.model = model || null;
    state.selected = null;
    state.hover = null;
    state.query = '';
    els.search.value = '';
    ACTION_ORDER.forEach(function (action) {
      state.filters[action] = true;
    });
    if (state.status !== 'planning' && state.status !== 'parsing') {
      state.status = state.model ? 'ready' : 'idle';
      state.statusMessage = '';
    }
    state.needsFit = true;
    els.app.classList.remove('has-selection');
    renderAll();
    if (state.mode === 'graph' && state.needsFit) {
      requestAnimationFrame(function () {
        if (state.needsFit && state.mode === 'graph') {
          if (fitGraph()) state.needsFit = false;
        }
      });
    }
  }

  function setMode(mode) {
    if (state.mode === mode) return;
    state.mode = mode;
    var graph = mode === 'graph';
    els.tabGraph.setAttribute('aria-selected', graph ? 'true' : 'false');
    els.tabList.setAttribute('aria-selected', graph ? 'false' : 'true');
    els.graphView.hidden = !graph;
    els.listView.hidden = graph;
    if (graph) {
      requestAnimationFrame(function () {
        if (state.needsFit) {
          if (fitGraph()) state.needsFit = false;
        } else {
          applyTransform();
        }
      });
    }
  }

  function setStatus(name, message) {
    state.status = name || 'idle';
    state.statusMessage = message || '';
    if (state.status === 'ready') state.statusMessage = '';
    renderStatusBar();
    renderPlanButton();
    renderOverlay();
  }

  function handleIncoming(raw) {
    var message;
    try {
      message = typeof raw === 'string' ? JSON.parse(raw) : raw;
    } catch (error) {
      return;
    }
    if (!message || typeof message !== 'object') return;
    switch (message.type) {
      case 'init':
        setLocale(message.locale);
        applyStaticText();
        renderAll();
        break;
      case 'model':
        loadModel(message.model);
        break;
      case 'empty':
        state.status = 'idle';
        state.statusMessage = '';
        loadModel(null);
        break;
      case 'status':
        setStatus(message.state, message.message);
        break;
      default:
        break;
    }
  }

  // ---------------------------------------------------------------- events

  function bindEvents() {
    els.search.addEventListener('input', function () {
      state.query = els.search.value;
      refreshContent();
    });
    els.tabGraph.addEventListener('click', function () { setMode('graph'); });
    els.tabList.addEventListener('click', function () { setMode('list'); });
    els.btnPlan.addEventListener('click', function () {
      if (!isBusy()) send({ op: 'plan' });
    });
    els.emptyPlan.addEventListener('click', function () {
      if (!isBusy()) send({ op: 'plan' });
    });
    els.btnReload.addEventListener('click', function () {
      if (!isBusy()) send({ op: 'reload' });
    });
    els.zoomIn.addEventListener('click', function () { zoomCenter(1.2); });
    els.zoomOut.addEventListener('click', function () { zoomCenter(1 / 1.2); });
    els.zoomFit.addEventListener('click', function () {
      if (fitGraph()) state.needsFit = false;
    });

    els.graph.addEventListener('wheel', function (event) {
      if (!state.model) return;
      event.preventDefault();
      var rect = els.graph.getBoundingClientRect();
      var px = event.clientX - rect.left;
      var py = event.clientY - rect.top;
      var delta = event.deltaMode === 1 ? event.deltaY * 32 : event.deltaY;
      zoomAt(px, py, Math.exp(-delta * 0.0015));
    }, { passive: false });

    els.graph.addEventListener('pointerdown', function (event) {
      if (event.button !== 0) return;
      if (event.target && event.target.closest && event.target.closest('.node')) return;
      drag = {
        pointerId: event.pointerId,
        x: event.clientX,
        y: event.clientY,
        tx: state.view.tx,
        ty: state.view.ty,
        moved: false
      };
      try { els.graph.setPointerCapture(event.pointerId); } catch (error) { /* ignore */ }
    });
    els.graph.addEventListener('pointermove', function (event) {
      if (!drag) return;
      var dx = event.clientX - drag.x;
      var dy = event.clientY - drag.y;
      if (!drag.moved && (Math.abs(dx) > 3 || Math.abs(dy) > 3)) {
        drag.moved = true;
        els.graphView.classList.add('panning');
      }
      if (drag.moved) {
        state.view.tx = drag.tx + dx;
        state.view.ty = drag.ty + dy;
        applyTransform();
      }
    });
    function endDrag(event) {
      if (!drag) return;
      var current = drag;
      drag = null;
      try { els.graph.releasePointerCapture(current.pointerId); } catch (error) { /* ignore */ }
      els.graphView.classList.remove('panning');
      if (!current.moved && event.type === 'pointerup') clearSelection();
    }
    els.graph.addEventListener('pointerup', endDrag);
    els.graph.addEventListener('pointercancel', function () {
      drag = null;
      els.graphView.classList.remove('panning');
    });

    document.addEventListener('keydown', function (event) {
      if (event.key === 'Escape' && state.selected) clearSelection();
    });

    if (typeof ResizeObserver !== 'undefined') {
      new ResizeObserver(function () {
        if (state.needsFit && state.mode === 'graph') {
          if (fitGraph()) state.needsFit = false;
        }
      }).observe(els.canvasWrap);
    }
  }

  function init() {
    els.app = $('app');
    els.meta = $('meta');
    els.search = $('search');
    els.tabGraph = $('tab-graph');
    els.tabList = $('tab-list');
    els.btnPlan = $('btn-plan');
    els.btnPlanLabel = $('btn-plan-label');
    els.btnReload = $('btn-reload');
    els.summary = $('summary');
    els.progress = $('progress');
    els.canvasWrap = $('canvas-wrap');
    els.graphView = $('graph-view');
    els.listView = $('list-view');
    els.graph = $('graph');
    els.viewport = $('viewport');
    els.listBody = $('list-body');
    els.empty = $('empty');
    els.emptyTitle = $('empty-title');
    els.emptyBody = $('empty-body');
    els.emptyPlan = $('empty-plan');
    els.detailsDefault = $('details-default');
    els.detailsBody = $('details-body');
    els.statusbar = $('statusbar');
    els.statusText = $('status-text');
    els.statusRight = $('status-right');
    els.zoomIn = $('zoom-in');
    els.zoomOut = $('zoom-out');
    els.zoomFit = $('zoom-fit');

    bindEvents();
    applyStaticText();
    renderAll();
    if (window.openidea && typeof window.openidea.onMessage === 'function') {
      window.openidea.onMessage(handleIncoming);
    }
    send({ op: 'ready' });
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
