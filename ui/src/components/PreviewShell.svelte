<script lang="ts">
  let mode = $state<"phone" | "desktop">("desktop");
  let frame = $state<HTMLIFrameElement | null>(null);
  let themeLabel = $state<"dark" | "light">("dark");
  let collapsed = $state(false);
  let showUpdate = $state(true);

  function send(type: string) {
    frame?.contentWindow?.postMessage({ type }, "*");
  }

  function toggleTheme() {
    themeLabel = themeLabel === "dark" ? "light" : "dark";
    send("ss-theme");
  }

  function toggleSidebar() {
    collapsed = !collapsed;
    send("ss-sidebar");
  }

  function toggleUpdate() {
    showUpdate = !showUpdate;
    send("ss-update");
  }
</script>

<div class="inspector">
  <header class="inspector-bar">
    <div class="insp-title">
      <span class="dot-live"></span>
      <strong>Super Send · Pencil Doodle UI Inspector</strong>
      <span class="tag">UI Only · Mock Data</span>
    </div>

    <div class="insp-controls">
      <div class="seg">
        <button
          type="button"
          class={mode === "desktop" ? "on" : ""}
          onclick={() => (mode = "desktop")}
        >
          Desktop
        </button>
        <button
          type="button"
          class={mode === "phone" ? "on" : ""}
          onclick={() => (mode = "phone")}
        >
          Phone (390×820)
        </button>
      </div>

      {#if mode === "desktop"}
        <button type="button" class="ctrl-btn" onclick={toggleSidebar}>
          {collapsed ? "Expand Chats" : "Collapse Chats"}
        </button>
      {/if}

      <button type="button" class="ctrl-btn" onclick={toggleTheme}>
        {themeLabel === "dark" ? "Light Paper" : "Dark Chalk"}
      </button>

      <button type="button" class="ctrl-btn" onclick={() => send("ss-qr")}>
        QR Modal
      </button>

      <button type="button" class="ctrl-btn" onclick={() => send("ss-settings")}>
        Settings
      </button>

      <button type="button" class="ctrl-btn" onclick={toggleUpdate}>
        {showUpdate ? "Hide Update" : "Show Update"}
      </button>
    </div>
  </header>

  <div class="stage">
    <div class="device-frame {mode}">
      {#if mode === "phone"}
        <div class="notch" aria-hidden="true"></div>
      {/if}
      <iframe
        bind:this={frame}
        src="/?preview=1&embed=1"
        title="Super Send UI Preview"
        class="app-frame"
      ></iframe>
    </div>
  </div>
</div>

<style>
  .inspector {
    width: 100%;
    height: 100%;
    display: flex;
    flex-direction: column;
    background: #141417;
    color: #f4f4f5;
    overflow: hidden;
  }

  .inspector-bar {
    min-height: 50px;
    padding: 7px 14px;
    background: #09090b;
    border-bottom: 1.5px solid #2b2b34;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    font-family: system-ui, -apple-system, sans-serif;
    font-size: 12.5px;
    z-index: 100;
  }

  .insp-title {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .insp-title strong {
    font-family: system-ui, -apple-system, sans-serif !important;
    font-size: 13px;
  }
  .dot-live {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: #34d399;
  }
  .tag {
    font-size: 11px;
    padding: 2px 8px;
    border-radius: 999px;
    background: #23232a;
    color: #c8c8d0;
    border: 1px solid #35353f;
  }

  .insp-controls {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .seg {
    display: inline-flex;
    border: 1px solid #35353f;
    border-radius: 8px;
    overflow: hidden;
    background: #16161b;
  }
  .seg button {
    border: none;
    background: transparent;
    color: #a8a8b4;
    padding: 5px 10px;
    font-size: 12px;
    font-weight: 600;
    font-family: system-ui, sans-serif;
  }
  .seg button.on {
    background: #f4f4f5;
    color: #0b0b0e;
  }

  .ctrl-btn {
    border: 1px solid #35353f;
    background: #1a1a20;
    color: #ececf1;
    padding: 5px 10px;
    border-radius: 8px;
    font-size: 12px;
    font-weight: 600;
    font-family: system-ui, sans-serif;
  }
  .ctrl-btn:hover {
    background: #26262f;
    border-color: #6b6b78;
  }

  .stage {
    flex: 1;
    min-height: 0;
    display: grid;
    place-items: center;
    padding: 16px;
    overflow: auto;
    background-image: radial-gradient(rgba(255, 255, 255, 0.08) 1px, transparent 1px);
    background-size: 20px 20px;
  }

  .device-frame {
    position: relative;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    box-shadow: 0 24px 64px rgba(0, 0, 0, 0.7);
    background: #0e0e11;
    transition: width 220ms ease, height 220ms ease, border-radius 220ms ease;
  }

  .device-frame.desktop {
    width: min(1240px, 100%);
    height: min(790px, 100%);
    border-radius: 14px;
    border: 2px solid #35353f;
  }

  .device-frame.phone {
    width: 390px;
    height: min(820px, calc(100vh - 96px));
    border-radius: 40px;
    border: 9px solid #1e1e24;
    outline: 2px solid #3e3e49;
    padding-top: 26px;
    background: #0b0b0d;
  }

  .notch {
    position: absolute;
    top: 7px;
    left: 50%;
    transform: translateX(-50%);
    width: 88px;
    height: 16px;
    border-radius: 999px;
    background: #000000;
    border: 1px solid #2a2a32;
    z-index: 90;
    pointer-events: none;
  }

  .app-frame {
    width: 100%;
    height: 100%;
    border: none;
    display: block;
    background: #0e0e11;
  }
</style>
