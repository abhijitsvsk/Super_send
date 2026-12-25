<script lang="ts">
  import { store } from "../lib/store.svelte";
</script>

{#if store.toasts.length > 0}
  <div class="toast-host" aria-live="polite" aria-atomic="true">
    {#each store.toasts as toast (toast.id)}
      <div class="toast anim-toast {toast.kind}">
        {toast.text}
      </div>
    {/each}
  </div>
{/if}

<style>
  .toast-host {
    position: fixed;
    left: 50%;
    bottom: max(18px, env(safe-area-inset-bottom));
    transform: translateX(-50%);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    z-index: 60;
    pointer-events: none;
    max-width: min(92vw, 420px);
  }

  .toast {
    padding: 8px 14px;
    border-radius: var(--radius-pill);
    background: var(--bg-elevated);
    border: 1px solid var(--border-strong);
    color: var(--ink);
    font-size: 12.5px;
    font-weight: 600;
    box-shadow: var(--shadow-md);
    text-align: center;
  }

  .toast.success {
    border-color: var(--accent-border);
  }

  .toast.error {
    background: var(--status-error-bg);
    border-color: var(--status-error);
    color: var(--status-error);
  }
</style>
