<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>Release Dependency Architecture</title>
  <script src="https://cdn.tailwindcss.com"></script>
  <link rel="preconnect" href="https://fonts.googleapis.com" />
  <link rel="preconnect" href="https://fonts.gstatic.com" crossorigin />
  <link href="https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600;700&family=JetBrains+Mono:wght@400;500&display=swap" rel="stylesheet" />
  <style>
    body {
      font-family: 'Inter', -apple-system, BlinkMacSystemFont, sans-serif;
    }
    .font-mono-ver {
      font-family: 'JetBrains Mono', monospace;
    }

    /* Smooth transitions for nodes and connecting SVG paths */
    .flow-edge {
      fill: none;
      transition: stroke-opacity 0.25s ease, stroke-width 0.25s ease, stroke 0.25s ease;
    }
    .flow-node {
      transition: opacity 0.25s ease, transform 0.2s ease, box-shadow 0.2s ease, border-color 0.2s ease;
      cursor: pointer;
    }
    .flow-node:hover {
      transform: translateY(-1px);
    }

    /* Subtle dot-grid background for engineering dashboard feel */
    .canvas-bg {
      background-color: #f8fafc;
      background-image: radial-gradient(#cbd5e1 1px, transparent 1px);
      background-size: 20px 20px;
    }

    /* Custom scrollbar for smaller viewports */
    ::-webkit-scrollbar {
      width: 6px;
      height: 6px;
    }
    ::-webkit-scrollbar-track {
      background: transparent;
    }
    ::-webkit-scrollbar-thumb {
      background: #cbd5e1;
      border-radius: 9999px;
    }
  </style>
</head>
<body class="bg-slate-50 text-slate-800 antialiased min-h-screen flex flex-col">

  <!-- Top Header & Filter Toolbar -->
  <header class="sticky top-0 z-30 bg-white/90 backdrop-blur-md border-b border-slate-200 px-4 sm:px-6 py-3.5 shadow-sm">
    <div class="max-w-7xl mx-auto flex flex-col lg:flex-row lg:items-center lg:justify-between gap-3">
      <!-- Title -->
      <div class="flex items-center gap-3">
        <div class="w-9 h-9 rounded-lg bg-slate-800 text-white flex items-center justify-center shadow-sm shrink-0">
          <svg class="w-5 h-5" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
            <path stroke-linecap="round" stroke-linejoin="round" d="M4 6h4v4H4V6zm12 0h4v4h-4V6zM4 14h4v4H4v-4zm6-4h4v4h-4v-4zm6 4h4v4h-4v-4zM8 8h2v2M8 16h2v-2m4-4h2V8m-2 6h2v2" />
          </svg>
        </div>
        <div>
          <h1 class="text-base sm:text-lg font-semibold text-slate-900 leading-tight">
            Release Dependency Architecture
          </h1>
          <p class="text-xs text-slate-500">
            Layered 3-column flow replacing force-directed graph
          </p>
        </div>
      </div>

      <!-- Interactive Filter Bar -->
      <div class="flex flex-wrap items-center gap-1.5" id="filter-bar" role="tablist" aria-label="Release Train Filter">
        <button data-filter="all" class="filter-btn px-3 py-1.5 text-xs font-medium rounded-lg border transition-all">
          All
        </button>
        <button data-filter="winter" class="filter-btn px-3 py-1.5 text-xs font-medium rounded-lg border transition-all">
          Winter release
        </button>
        <button data-filter="autumn" class="filter-btn px-3 py-1.5 text-xs font-medium rounded-lg border transition-all">
          Autumn release
        </button>
        <button data-filter="late-summer" class="filter-btn px-3 py-1.5 text-xs font-medium rounded-lg border transition-all">
          Late summer release
        </button>
        <div class="w-px h-5 bg-slate-200 mx-1 hidden sm:block"></div>
        <button id="reset-btn" class="px-3 py-1.5 text-xs font-medium rounded-lg border border-slate-200 bg-white text-slate-600 hover:bg-slate-100 hover:text-slate-900 transition-all flex items-center gap-1.5">
          <svg class="w-3.5 h-3.5" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
            <path stroke-linecap="round" stroke-linejoin="round" d="M4 4v5h5M20 20v-5h-5M5.64 18.36A9 9 0 0020 12M18.36 5.64A9 9 0 004 12" />
          </svg>
          Reset
        </button>
      </div>
    </div>
  </header>

  <!-- Main Visualization Workspace -->
  <main class="flex-1 max-w-7xl w-full mx-auto px-4 sm:px-6 py-5 flex flex-col gap-4">

    <!-- Compact Legend & Active Status Bar -->
    <div class="flex flex-col sm:flex-row sm:items-center justify-between gap-2 bg-white border border-slate-200 rounded-xl px-4 py-2.5 shadow-sm">
      <div class="flex flex-wrap items-center gap-x-5 gap-y-2 text-xs font-medium text-slate-600">
        <div class="flex items-center gap-2">
          <span class="w-3 h-3 rounded-sm bg-slate-700 border border-slate-900 inline-block"></span>
          <span>Release Trains</span>
        </div>
        <div class="flex items-center gap-2">
          <span class="w-3 h-3 rounded-sm bg-teal-600 border border-teal-800 inline-block"></span>
          <span>Components &amp; Versions</span>
        </div>
        <div class="flex items-center gap-2">
          <span class="w-3 h-3 rounded-sm bg-orange-500 border border-orange-700 inline-block"></span>
          <span>Deployment Stages</span>
        </div>
      </div>
      <div id="status-indicator" class="text-xs text-slate-500 flex items-center gap-1.5">
        <span class="w-2 h-2 rounded-full bg-teal-500"></span>
        <span>Showing: <strong class="text-slate-800">Winter release</strong> &middot; Click any node to pin focus</span>
      </div>
    </div>

    <!-- Scrollable Diagram Container -->
    <div class="canvas-bg relative border border-slate-200 rounded-2xl shadow-sm overflow-x-auto">
      <div id="diagram-wrapper" class="relative min-w-[780px] px-6 sm:px-10 py-6">
        <!-- SVG Layer for Smooth Cubic Bézier Curves -->
        <svg id="connections-svg" class="absolute inset-0 w-full h-full pointer-events-none z-0"></svg>

        <!-- 3-Column Grid Layout -->
        <div class="relative z-10 grid grid-cols-12 gap-4 items-stretch">

          <!-- Column 1: Release Trains -->
          <section class="col-span-3 flex flex-col">
            <div class="mb-4 pb-2 border-b border-slate-200/80 flex items-center justify-between">
              <h2 class="text-xs font-semibold uppercase tracking-wider text-slate-500">
                Release Trains
              </h2>
              <span class="text-[11px] font-mono-ver text-slate-400 bg-white px-1.5 py-0.5 rounded border border-slate-200">3</span>
            </div>
            <div id="col-trains" class="flex-1 flex flex-col justify-center gap-10 py-4"></div>
          </section>

          <!-- Spacer for curves -->
          <div class="col-span-1"></div>

          <!-- Column 2: Components & Versions -->
          <section class="col-span-4 flex flex-col">
            <div class="mb-4 pb-2 border-b border-slate-200/80 flex items-center justify-between">
              <h2 class="text-xs font-semibold uppercase tracking-wider text-slate-500">
                Components &amp; Versions
              </h2>
              <span id="component-count" class="text-[11px] font-mono-ver text-slate-400 bg-white px-1.5 py-0.5 rounded border border-slate-200">10</span>
            </div>
            <div id="col-components" class="flex-1 flex flex-col justify-between gap-2"></div>
          </section>

          <!-- Spacer for curves -->
          <div class="col-span-1"></div>

          <!-- Column 3: Deployment Stages -->
          <section class="col-span-3 flex flex-col">
            <div class="mb-4 pb-2 border-b border-slate-200/80 flex items-center justify-between">
              <h2 class="text-xs font-semibold uppercase tracking-wider text-slate-500">
                Deployment Stages
              </h2>
              <span class="text-[11px] font-mono-ver text-slate-400 bg-white px-1.5 py-0.5 rounded border border-slate-200">4</span>
            </div>
            <div id="col-stages" class="flex-1 flex flex-col justify-center gap-8 py-4"></div>
          </section>

        </div>
      </div>
    </div>

    <!-- Subtle Footer Tip -->
    <p class="text-[11px] text-slate-400 text-center">
      Hover any Release Train, Component, or Stage for details and path highlighting. Click a node to lock selection; click again or press Reset to clear.
    </p>
  </main>

  <!-- Floating Tooltip -->
  <div id="tooltip" class="fixed z-50 pointer-events-none opacity-0 transition-opacity duration-150 bg-slate-900/95 text-white text-xs rounded-xl shadow-xl border border-slate-700/80 px-3.5 py-2.5 max-w-xs backdrop-blur-sm">
    <div id="tooltip-content"></div>
  </div>

  <script>
    /**
     * Exact dataset from the user's screenshot:
     * 3 Release Trains, 10 Components per train (exact versions), 4 Deployment Stages.
     */
    const RELEASE_TRAINS = [
      {
        id: 'late-summer',
        name: 'Late summer release',
        short: 'Late summer',
        minor: '2.0',
        date: 'Aug 2026',
        components: {
          'catalog-api': '1.2.0',
          'search-indexer': '1.2.0',
          'notification': '1.2.0',
          'auth-service': '2.2.0',
          'checkout-api': '2.2.0',
          'storefront': '3.2.0',
          'payment-gateway': '4.2.0',
          'inventory': '2.2.0',
          'ledger': '3.2.0',
          'recommender': '0.2.0'
        }
      },
      {
        id: 'autumn',
        name: 'Autumn release',
        short: 'Autumn',
        minor: '3.0',
        date: 'Oct 2026',
        components: {
          'catalog-api': '1.3.0',
          'search-indexer': '1.3.0',
          'notification': '1.3.0',
          'auth-service': '2.3.0',
          'checkout-api': '2.3.0',
          'storefront': '3.3.0',
          'payment-gateway': '4.3.0',
          'inventory': '2.3.0',
          'ledger': '3.3.0',
          'recommender': '0.3.0'
        }
      },
      {
        id: 'winter',
        name: 'Winter release',
        short: 'Winter',
        minor: '4.0',
        date: 'Dec 2026',
        components: {
          'catalog-api': '1.4.0',
          'search-indexer': '1.4.0',
          'notification': '1.4.0',
          'auth-service': '2.4.0',
          'checkout-api': '2.4.0',
          'storefront': '3.4.0',
          'payment-gateway': '4.4.0',
          'inventory': '2.4.0',
          'ledger': '3.4.0',
          'recommender': '0.4.0'
        }
      }
    ];

    const COMPONENT_NAMES = [
      'catalog-api',
      'search-indexer',
      'notification',
      'auth-service',
      'checkout-api',
      'storefront',
      'payment-gateway',
      'inventory',
      'ledger',
      'recommender'
    ];

    const STAGES = [
      { id: 'dev', name: 'dev', label: 'Development' },
      { id: 'qa', name: 'qa', label: 'Quality Assurance' },
      { id: 'staging', name: 'staging', label: 'Pre-Production' },
      { id: 'prod', name: 'prod', label: 'Production' }
    ];

    /**
     * Application state:
     * Default focus is 'winter' (matching the user's screenshot).
     */
    const state = {
      activeTrainFilter: 'winter', // 'all' | 'winter' | 'autumn' | 'late-summer'
      pinnedNode: null,            // { type: 'train'|'component'|'stage', id: string } | null
      hoveredNode: null            // { type: 'train'|'component'|'stage', id: string } | null
    };

    // Build flat edges list for fast connectivity lookups
    const EDGES = [];
    RELEASE_TRAINS.forEach(train => {
      COMPONENT_NAMES.forEach(compName => {
        EDGES.push({ fromType: 'train', from: train.id, toType: 'component', to: compName, trainId: train.id });
      });
    });
    COMPONENT_NAMES.forEach(compName => {
      STAGES.forEach(stage => {
        EDGES.push({ fromType: 'component', from: compName, toType: 'stage', to: stage.id });
      });
    });

    // DOM References
    const colTrains = document.getElementById('col-trains');
    const colComponents = document.getElementById('col-components');
    const colStages = document.getElementById('col-stages');
    const svg = document.getElementById('connections-svg');
    const diagramWrapper = document.getElementById('diagram-wrapper');
    const statusIndicator = document.getElementById('status-indicator');
    const tooltip = document.getElementById('tooltip');
    const tooltipContent = document.getElementById('tooltip-content');
    const filterButtons = document.querySelectorAll('.filter-btn');
    const resetBtn = document.getElementById('reset-btn');

    /**
     * Render all 3 columns of card/pill nodes.
     */
    function renderNodes() {
      // 1. Release Trains (Left)
      colTrains.innerHTML = RELEASE_TRAINS.map(train => `
        <div
          class="flow-node group relative bg-slate-700 text-white border-2 border-slate-800 rounded-xl px-4 py-3.5 shadow-sm hover:shadow-md select-none"
          data-type="train"
          data-id="${train.id}"
          role="button"
          tabindex="0"
        >
          <div class="flex items-center justify-between gap-2">
            <span class="font-semibold text-sm leading-tight">${train.name}</span>
            <span class="w-2.5 h-2.5 rounded-full bg-slate-400 group-hover:bg-white transition-colors shrink-0"></span>
          </div>
          <div class="mt-1.5 flex items-center justify-between text-[11px] text-slate-300">
            <span>${Object.keys(train.components).length} components</span>
            <span class="font-mono-ver">${train.date}</span>
          </div>
        </div>
      `).join('');

      // 2. Components & Versions (Center)
      colComponents.innerHTML = COMPONENT_NAMES.map(compName => {
        const versionBadge = getDisplayVersion(compName);
        return `
          <div
            class="flow-node group relative bg-teal-600 text-white border border-teal-700 rounded-lg px-3.5 py-2 shadow-sm hover:shadow-md flex items-center justify-between gap-2 select-none"
            data-type="component"
            data-id="${compName}"
            role="button"
            tabindex="0"
          >
            <div class="flex items-center gap-2 min-w-0">
              <span class="w-1.5 h-1.5 rounded-full bg-teal-200 shrink-0"></span>
              <span class="text-xs sm:text-[13px] font-medium truncate">${compName}</span>
            </div>
            <span class="comp-version font-mono-ver text-[11px] font-medium bg-teal-800/70 text-teal-50 px-2 py-0.5 rounded-md border border-teal-500/40 shrink-0">
              ${versionBadge}
            </span>
          </div>
        `;
      }).join('');

      // 3. Deployment Stages (Right)
      colStages.innerHTML = STAGES.map(stage => `
        <div
          class="flow-node group relative bg-orange-500 text-white border-2 border-orange-600 rounded-xl px-4 py-3 shadow-sm hover:shadow-md select-none"
          data-type="stage"
          data-id="${stage.id}"
          role="button"
          tabindex="0"
        >
          <div class="flex items-center justify-between gap-2">
            <span class="font-semibold text-sm uppercase tracking-wide">${stage.name}</span>
            <span class="w-2.5 h-2.5 rounded-full bg-orange-200 group-hover:bg-white transition-colors shrink-0"></span>
          </div>
          <div class="mt-0.5 text-[11px] text-orange-100">
            ${stage.label}
          </div>
        </div>
      `).join('');

      attachNodeListeners();
    }

    /**
     * Returns the version string to display inside a component pill
     * based on the currently focused release train.
     */
    function getDisplayVersion(compName) {
      if (state.activeTrainFilter !== 'all') {
        const train = RELEASE_TRAINS.find(t => t.id === state.activeTrainFilter);
        if (train) return train.components[compName];
      }
      // In "All" mode show the version range (e.g., 1.2–1.4)
      const first = RELEASE_TRAINS[0].components[compName].split('.').slice(0, 2).join('.');
      const last = RELEASE_TRAINS[RELEASE_TRAINS.length - 1].components[compName].split('.').slice(0, 2).join('.');
      return `${first}–${last}`;
    }

    /**
     * Updates version badges inside component cards without re-rendering DOM.
     */
    function updateVersionBadges() {
      document.querySelectorAll('.flow-node[data-type="component"]').forEach(el => {
        const compId = el.dataset.id;
        const badge = el.querySelector('.comp-version');
        if (badge) badge.textContent = getDisplayVersion(compId);
      });
    }

    /**
     * Compute and draw smooth cubic Bézier SVG paths between columns.
     */
    function drawConnections() {
      const wrapperRect = diagramWrapper.getBoundingClientRect();
      svg.setAttribute('viewBox', `0 0 ${wrapperRect.width} ${wrapperRect.height}`);
      svg.setAttribute('width', wrapperRect.width);
      svg.setAttribute('height', wrapperRect.height);

      const getAnchor = (type, id, side) => {
        const el = document.querySelector(`.flow-node[data-type="${type}"][data-id="${id}"]`);
        if (!el) return null;
        const r = el.getBoundingClientRect();
        return {
          x: (side === 'right' ? r.right : r.left) - wrapperRect.left,
          y: r.top + r.height / 2 - wrapperRect.top
        };
      };

      const pathElements = [];

      EDGES.forEach((edge, idx) => {
        const start = getAnchor(edge.fromType, edge.from, 'right');
        const end = getAnchor(edge.toType, edge.to, 'left');
        if (!start || !end) return;

        const dx = end.x - start.x;
        const c1x = start.x + dx * 0.45;
        const c2x = end.x - dx * 0.45;
        const d = `M ${start.x.toFixed(1)} ${start.y.toFixed(1)} C ${c1x.toFixed(1)} ${start.y.toFixed(1)}, ${c2x.toFixed(1)} ${end.y.toFixed(1)}, ${end.x.toFixed(1)} ${end.y.toFixed(1)}`;

        pathElements.push(
          `<path
            class="flow-edge"
            data-index="${idx}"
            data-from-type="${edge.fromType}"
            data-from="${edge.from}"
            data-to-type="${edge.toType}"
            data-to="${edge.to}"
            d="${d}"
            stroke="#94a3b8"
            stroke-width="1.5"
            stroke-opacity="0.2"
          />`
        );
      });

      svg.innerHTML = pathElements.join('');
      applyHighlightState();
    }

    /**
     * Determine which nodes and edges should be highlighted vs dimmed.
     */
    function applyHighlightState() {
      const focus = state.hoveredNode || state.pinnedNode;
      const filter = state.activeTrainFilter;

      const highlightedNodes = new Set();
      const highlightedEdges = new Set();

      if (focus) {
        highlightedNodes.add(`${focus.type}:${focus.id}`);

        if (focus.type === 'train') {
          COMPONENT_NAMES.forEach(c => highlightedNodes.add(`component:${c}`));
          STAGES.forEach(s => highlightedNodes.add(`stage:${s.id}`));
          EDGES.forEach((e, i) => {
            if (e.fromType === 'train' && e.from === focus.id) highlightedEdges.add(i);
            if (e.fromType === 'component') highlightedEdges.add(i);
          });
        } else if (focus.type === 'component') {
          if (filter !== 'all') {
            highlightedNodes.add(`train:${filter}`);
          } else {
            RELEASE_TRAINS.forEach(t => highlightedNodes.add(`train:${t.id}`));
          }
          STAGES.forEach(s => highlightedNodes.add(`stage:${s.id}`));
          EDGES.forEach((e, i) => {
            const matchesTrain = e.fromType === 'train' && e.to === focus.id && (filter === 'all' || e.from === filter);
            const matchesStage = e.fromType === 'component' && e.from === focus.id;
            if (matchesTrain || matchesStage) highlightedEdges.add(i);
          });
        } else if (focus.type === 'stage') {
          if (filter !== 'all') {
            highlightedNodes.add(`train:${filter}`);
          } else {
            RELEASE_TRAINS.forEach(t => highlightedNodes.add(`train:${t.id}`));
          }
          COMPONENT_NAMES.forEach(c => highlightedNodes.add(`component:${c}`));
          EDGES.forEach((e, i) => {
            const matchesTrain = e.fromType === 'train' && (filter === 'all' || e.from === filter);
            const matchesStage = e.toType === 'stage' && e.to === focus.id;
            if (matchesTrain || matchesStage) highlightedEdges.add(i);
          });
        }
      } else if (filter !== 'all') {
        highlightedNodes.add(`train:${filter}`);
        COMPONENT_NAMES.forEach(c => highlightedNodes.add(`component:${c}`));
        STAGES.forEach(s => highlightedNodes.add(`stage:${s.id}`));
        EDGES.forEach((e, i) => {
          if (e.fromType === 'train' && e.from === filter) highlightedEdges.add(i);
          if (e.fromType === 'component') highlightedEdges.add(i);
        });
      } else {
        // Show all brightly
        RELEASE_TRAINS.forEach(t => highlightedNodes.add(`train:${t.id}`));
        COMPONENT_NAMES.forEach(c => highlightedNodes.add(`component:${c}`));
        STAGES.forEach(s => highlightedNodes.add(`stage:${s.id}`));
        EDGES.forEach((_, i) => highlightedEdges.add(i));
      }

      // Apply visual styling to nodes
      document.querySelectorAll('.flow-node').forEach(el => {
        const key = `${el.dataset.type}:${el.dataset.id}`;
        const isHighlighted = highlightedNodes.has(key);
        const isPinned = state.pinnedNode && state.pinnedNode.type === el.dataset.type && state.pinnedNode.id === el.dataset.id;

        el.style.opacity = isHighlighted ? '1' : '0.28';
        if (isPinned) {
          el.classList.add('ring-2', 'ring-offset-2', 'ring-slate-900');
        } else {
          el.classList.remove('ring-2', 'ring-offset-2', 'ring-slate-900');
        }
      });

      // Apply visual styling to SVG paths
      const isFocused = Boolean(focus);
      document.querySelectorAll('.flow-edge').forEach(path => {
        const idx = Number(path.dataset.index);
        const fromType = path.dataset.fromType;
        const active = highlightedEdges.has(idx);

        if (active) {
          const isTrainEdge = fromType === 'train';
          path.setAttribute('stroke', isTrainEdge ? '#0f766e' : '#ea580c');
          path.setAttribute('stroke-width', isFocused ? '2.2' : (filter === 'all' ? '1.35' : '1.8'));
          path.setAttribute('stroke-opacity', isFocused ? '0.85' : (filter === 'all' ? '0.32' : '0.55'));
        } else {
          path.setAttribute('stroke', '#94a3b8');
          path.setAttribute('stroke-width', '1');
          path.setAttribute('stroke-opacity', '0.07');
        }
      });

      updateFilterButtonsUI();
      updateStatusText();
    }

    /**
     * Sync top filter bar button styles.
     */
    function updateFilterButtonsUI() {
      filterButtons.forEach(btn => {
        const isActive = btn.dataset.filter === state.activeTrainFilter;
        if (isActive) {
          btn.className = 'filter-btn px-3 py-1.5 text-xs font-semibold rounded-lg border bg-slate-800 text-white border-slate-900 shadow-sm transition-all';
        } else {
          btn.className = 'filter-btn px-3 py-1.5 text-xs font-medium rounded-lg border bg-white text-slate-600 border-slate-200 hover:bg-slate-100 hover:text-slate-900 transition-all';
        }
      });
    }

    /**
     * Update the subtle status indicator text.
     */
    function updateStatusText() {
      const target = state.pinnedNode;
      if (target) {
        statusIndicator.innerHTML = `
          <span class="w-2 h-2 rounded-full bg-orange-500"></span>
          <span>Pinned: <strong class="text-slate-800">${target.id}</strong> (${target.type}) &middot; Click again to unpin</span>
        `;
      } else if (state.activeTrainFilter === 'all') {
        statusIndicator.innerHTML = `
          <span class="w-2 h-2 rounded-full bg-slate-600"></span>
          <span>Showing: <strong class="text-slate-800">All 3 Release Trains</strong> &middot; 30 component versions</span>
        `;
      } else {
        const train = RELEASE_TRAINS.find(t => t.id === state.activeTrainFilter);
        statusIndicator.innerHTML = `
          <span class="w-2 h-2 rounded-full bg-teal-500"></span>
          <span>Showing: <strong class="text-slate-800">${train ? train.name : ''}</strong> &middot; Click any node to pin focus</span>
        `;
      }
    }

    /**
     * Render rich contextual hover tooltip.
     */
    function showTooltip(event, type, id) {
      let html = '';

      if (type === 'train') {
        const train = RELEASE_TRAINS.find(t => t.id === id);
        if (!train) return;
        html = `
          <div class="font-semibold text-white text-sm mb-1">${train.name}</div>
          <div class="text-slate-300 space-y-0.5">
            <div>Release date: <span class="text-white font-mono-ver">${train.date}</span></div>
            <div>Components: <span class="text-white font-mono-ver">10</span></div>
            <div>Active stages: <span class="text-orange-300 font-medium">dev, qa, staging, prod</span></div>
          </div>
        `;
      } else if (type === 'component') {
        const activeTrain = state.activeTrainFilter !== 'all'
          ? RELEASE_TRAINS.find(t => t.id === state.activeTrainFilter)
          : null;

        const versionRows = RELEASE_TRAINS.map(t => {
          const isCurrent = activeTrain && activeTrain.id === t.id;
          return `
            <div class="flex items-center justify-between gap-4 ${isCurrent ? 'text-teal-300 font-semibold' : 'text-slate-300'}">
              <span>${t.short}:</span>
              <span class="font-mono-ver">${t.components[id]}</span>
            </div>
          `;
        }).join('');

        html = `
          <div class="font-semibold text-white text-sm mb-1.5 flex items-center gap-1.5">
            <span class="w-2 h-2 rounded-full bg-teal-400"></span>
            ${id}
          </div>
          <div class="space-y-0.5 border-t border-slate-700/80 pt-1.5">
            ${versionRows}
          </div>
          <div class="mt-1.5 pt-1.5 border-t border-slate-700/80 text-[11px] text-orange-300">
            Stages: dev &rarr; qa &rarr; staging &rarr; prod
          </div>
        `;
      } else if (type === 'stage') {
        const stage = STAGES.find(s => s.id === id);
        const trainLabel = state.activeTrainFilter === 'all'
          ? 'All 3 release trains'
          : RELEASE_TRAINS.find(t => t.id === state.activeTrainFilter)?.name;
        html = `
          <div class="font-semibold text-orange-300 text-sm uppercase mb-1">${stage.name} Stage</div>
          <div class="text-slate-300 space-y-0.5">
            <div>Environment: <span class="text-white">${stage.label}</span></div>
            <div>Active train: <span class="text-white">${trainLabel}</span></div>
            <div>Deployed components: <span class="text-white font-mono-ver">10</span></div>
          </div>
        `;
      }

      tooltipContent.innerHTML = html;
      tooltip.classList.remove('opacity-0');
      positionTooltip(event);
    }

    function positionTooltip(event) {
      const padding = 14;
      const rect = tooltip.getBoundingClientRect();
      let x = event.clientX + padding;
      let y = event.clientY + padding;

      if (x + rect.width > window.innerWidth - 10) {
        x = event.clientX - rect.width - padding;
      }
      if (y + rect.height > window.innerHeight - 10) {
        y = event.clientY - rect.height - padding;
      }
      tooltip.style.left = `${x}px`;
      tooltip.style.top = `${y}px`;
    }

    function hideTooltip() {
      tooltip.classList.add('opacity-0');
    }

    /**
     * Attach hover & click listeners to all nodes.
     */
    function attachNodeListeners() {
      document.querySelectorAll('.flow-node').forEach(el => {
        const type = el.dataset.type;
        const id = el.dataset.id;

        el.addEventListener('mouseenter', (e) => {
          state.hoveredNode = { type, id };
          showTooltip(e, type, id);
          applyHighlightState();
        });

        el.addEventListener('mousemove', (e) => {
          positionTooltip(e);
        });

        el.addEventListener('mouseleave', () => {
          state.hoveredNode = null;
          hideTooltip();
          applyHighlightState();
        });

        el.addEventListener('click', () => {
          // If clicking a release train node, also switch the train filter for clarity
          if (type === 'train') {
            if (state.activeTrainFilter === id && !state.pinnedNode) {
              state.activeTrainFilter = 'all';
            } else {
              state.activeTrainFilter = id;
              state.pinnedNode = null;
            }
            updateVersionBadges();
            applyHighlightState();
            return;
          }

          // Toggle pin on component/stage
          if (state.pinnedNode && state.pinnedNode.type === type && state.pinnedNode.id === id) {
            state.pinnedNode = null;
          } else {
            state.pinnedNode = { type, id };
          }
          applyHighlightState();
        });
      });
    }

    // Filter bar button events
    filterButtons.forEach(btn => {
      btn.addEventListener('click', () => {
        state.activeTrainFilter = btn.dataset.filter;
        state.pinnedNode = null;
        updateVersionBadges();
        applyHighlightState();
      });
    });

    // Reset button restores default focused state (Winter release)
    resetBtn.addEventListener('click', () => {
      state.activeTrainFilter = 'winter';
      state.pinnedNode = null;
      state.hoveredNode = null;
      hideTooltip();
      updateVersionBadges();
      applyHighlightState();
    });

    // Redraw SVG curves smoothly on resize
    let resizeTimer;
    window.addEventListener('resize', () => {
      clearTimeout(resizeTimer);
      resizeTimer = setTimeout(drawConnections, 60);
    });

    // Initialize on load
    window.addEventListener('DOMContentLoaded', () => {
      renderNodes();
      requestAnimationFrame(() => {
        drawConnections();
      });
    });
  </script>
</body>
</html>