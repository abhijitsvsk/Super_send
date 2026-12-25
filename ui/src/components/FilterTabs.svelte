<script lang="ts">
  import { store } from "../lib/store.svelte";
  import type { FilterTab } from "../lib/types";

  const TABS: Array<{ id: FilterTab; label: string }> = [
    { id: "all", label: "All" },
    { id: "links", label: "Links" },
    { id: "files", label: "Files" },
    { id: "media", label: "Media" },
  ];

  const activeIndex = $derived(TABS.findIndex((t) => t.id === store.filterTab));
</script>

<div class="tabs-bar" role="tablist" aria-label="Filter messages">
  <div class="tabs-track">
    <div
      class="tabs-pill"
      style="transform: translateX({activeIndex * 100}%);"
      aria-hidden="true"
    ></div>
    {#each TABS as tab (tab.id)}
      <button
        type="button"
        role="tab"
        class="tab-btn"
        class:active={store.filterTab === tab.id}
        aria-selected={store.filterTab === tab.id}
        onclick={() => store.setTab(tab.id)}
      >
        {tab.label}
      </button>
    {/each}
  </div>
</div>

<style>
  .tabs-bar {
    padding: 8px 14px;
    background: var(--bg-surface);
    border-bottom: 1px solid var(--border);
    display: flex;
    align-items: center;
    flex-shrink: 0;
  }

  .tabs-track {
    position: relative;
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    background: var(--bg-canvas);
    border: 1px solid var(--border);
    border-radius: var(--radius-pill);
    padding: 3px;
    width: 100%;
    max-width: 360px;
  }

  .tabs-pill {
    position: absolute;
    top: 3px;
    bottom: 3px;
    left: 3px;
    width: calc((100% - 6px) / 4);
    border-radius: var(--radius-pill);
    background: var(--accent-soft);
    border: 1px solid var(--accent-border);
    transition: transform var(--t-mid) var(--ease-spring);
    pointer-events: none;
  }

  .tab-btn {
    position: relative;
    z-index: 1;
    border: none;
    background: transparent;
    padding: 5px 10px;
    border-radius: var(--radius-pill);
    font-size: 12.5px;
    font-weight: 600;
    color: var(--ink-muted);
    transition: color var(--t-fast) ease;
  }

  .tab-btn:hover {
    color: var(--ink-secondary);
  }

  .tab-btn.active {
    color: var(--accent);
  }

  @media (max-width: 759px) {
    .tabs-track {
      max-width: none;
    }
  }
</style>
