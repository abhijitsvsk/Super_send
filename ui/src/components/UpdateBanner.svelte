<script lang="ts">
  import Icon from "./Icon.svelte";
  import { store } from "../lib/store.svelte";
  import { api } from "../lib/api";
  import { formatBytes, formatMbps } from "../lib/format";

  const offer = $derived(store.pendingUpdate);
  const prog = $derived(offer ? store.transfers[`update:${offer.blake3_hash}`] : null);
  const pct = $derived(
    offer && prog && offer.size_bytes > 0
      ? Math.min(100, Math.round((prog.bytes_done / offer.size_bytes) * 100))
      : 0,
  );
</script>

{#if offer}
  <div class="update-banner anim-bubble" role="status">
    <div class="info">
      <div class="icon-wrap">
        <Icon name="download" size={16} />
      </div>
      <div class="copy">
        <strong>Update {offer.version_name} ready</strong>
        <span class="tabular">
          {#if prog}
            {formatBytes(prog.bytes_done)} / {formatBytes(offer.size_bytes)} · {pct}% · {formatMbps(prog.speed_bps)}
          {:else}
            {formatBytes(offer.size_bytes)} · Direct from your paired laptop
            {#if store.updateStatus}
              · {store.updateStatus}
            {/if}
          {/if}
        </span>
        {#if prog && offer.size_bytes > 0}
          <div class="ota-track" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
            <div class="ota-fill" style="width: {pct}%;"></div>
          </div>
        {/if}
      </div>
    </div>

    <div class="actions">
      {#if store.needsInstallPerm}
        <button
          type="button"
          class="btn-secondary"
          onclick={() => api.openInstallPermissionSettings()}
        >
          Allow Installs
        </button>
      {/if}
      <button
        type="button"
        class="btn-primary"
        disabled={store.updateInstalling}
        onclick={() => store.installUpdate()}
      >
        {store.updateInstalling ? "Installing…" : "Install Update"}
      </button>
      <button
        type="button"
        class="btn-close"
        onclick={() => store.dismissUpdate()}
        aria-label="Dismiss update"
      >
        <Icon name="close" size={15} />
      </button>
    </div>
  </div>
{/if}

<style>
  .update-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 9px 14px;
    background: var(--bg-elevated);
    border-bottom: 1px solid var(--accent-border);
    flex-wrap: wrap;
    flex-shrink: 0;
  }

  .info {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }

  .icon-wrap {
    width: 30px;
    height: 30px;
    border-radius: 9px;
    background: var(--accent);
    color: var(--accent-ink);
    display: grid;
    place-items: center;
    flex-shrink: 0;
  }

  .copy {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .copy strong {
    font-size: 13px;
    font-weight: 700;
  }

  .copy span {
    font-size: 11.5px;
    color: var(--ink-secondary);
  }

  .ota-track {
    margin-top: 5px;
    width: 100%;
    min-width: 180px;
    height: 5px;
    border-radius: 99px;
    background: var(--bg-canvas);
    border: 1px solid var(--border);
    overflow: hidden;
  }

  .ota-fill {
    height: 100%;
    background: var(--accent);
    transition: width 120ms linear;
  }

  .actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .btn-primary {
    border: none;
    background: var(--accent);
    color: var(--accent-ink);
    font-weight: 600;
    font-size: 12.5px;
    padding: 6px 12px;
    border-radius: var(--radius-sm);
  }
  .btn-secondary {
    border: 1.5px solid var(--border-strong);
    background: var(--bg-surface);
    color: var(--ink);
    font-weight: 600;
    font-size: 12.5px;
    padding: 6px 12px;
    border-radius: var(--radius-sm);
  }
  .btn-primary:disabled {
    opacity: 0.65;
    cursor: default;
  }

  .btn-close {
    width: 28px;
    height: 28px;
    border-radius: 8px;
    border: none;
    background: transparent;
    color: var(--ink-secondary);
    display: grid;
    place-items: center;
  }
  .btn-close:hover {
    background: var(--bg-hover);
  }
</style>
