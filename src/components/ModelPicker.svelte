<script lang="ts">
  import { untrack } from 'svelte';
  import { ChevronDown } from 'lucide-svelte';

  interface Props {
    value: string;
    /** Provider name for the messages, such as "Groq". */
    providerName: string;
    /** Loads the provider's model ids; throws with the reason. Without it the field is text only. */
    loadModels?: () => Promise<string[]>;
    /** When this text changes (Base URL, stored key), the next open loads the list again. */
    listSource?: string;
    /** Accessibility label applied to the text input. */
    inputAriaLabel?: string;
    /** Placeholder shown in the model text input. */
    placeholder?: string;
    /** Message shown when the provider returns an empty model list. */
    emptyText?: string;
    onChange: (model: string) => void;
  }

  let {
    value,
    providerName,
    loadModels,
    listSource = '',
    inputAriaLabel,
    placeholder = 'Model ID',
    emptyText,
    onChange,
  }: Props = $props();

  let open = $state(false);
  let loading = $state(false);
  let models = $state<string[] | null>(null);
  let loadError = $state<string | null>(null);
  let query = $state('');
  let root = $state<HTMLDivElement | null>(null);
  let inputEl = $state<HTMLInputElement | null>(null);
  let lastSource = untrack(() => listSource);
  let loadSeq = 0;

  $effect(() => {
    if (listSource !== lastSource) {
      lastSource = listSource;
      loadSeq += 1;
      open = false;
      loading = false;
      models = null;
      loadError = null;
    }
  });

  const shown = $derived.by(() => {
    if (!models) return [];
    const q = query.trim().toLowerCase();
    if (!q || q === value.toLowerCase()) return models;
    return models.filter((m) => m.toLowerCase().includes(q));
  });
  const notListed = $derived(models !== null && models.length > 0 && !models.includes(value));

  async function load() {
    if (!loadModels || loading) return;
    const seq = ++loadSeq;
    loading = true;
    loadError = null;
    try {
      const next = await loadModels();
      if (seq !== loadSeq) return;
      models = next;
    } catch (err) {
      if (seq !== loadSeq) return;
      loadError = err instanceof Error ? err.message : String(err);
    } finally {
      if (seq === loadSeq) loading = false;
    }
  }

  function toggle() {
    open = !open;
    if (open) {
      query = '';
      if (models === null) void load();
    } else if (inputEl) {
      query = '';
      inputEl.value = value;
    }
  }

  function pick(id: string) {
    open = false;
    query = '';
    if (inputEl) inputEl.value = id;
    if (id !== value) onChange(id);
  }

  function handleDocumentPointerDown(e: PointerEvent) {
    if (open && root && e.target instanceof Node && !root.contains(e.target)) {
      open = false;
    }
  }

  function handleDocumentKeyDown(e: KeyboardEvent) {
    if (open && e.key === 'Escape') {
      e.stopPropagation();
      e.preventDefault();
      open = false;
      query = '';
      if (inputEl) inputEl.value = value;
    }
  }
</script>

<svelte:document onpointerdown={handleDocumentPointerDown} onkeydown={handleDocumentKeyDown} />

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  bind:this={root}
  onmousedown={(e) => e.stopPropagation()}
  class="relative flex flex-col gap-1"
  data-no-drag
  data-tauri-drag-region="false"
>
  <div class="flex items-center gap-1.5">
    <input
      bind:this={inputEl}
      type="text"
      aria-label={inputAriaLabel}
      {value}
      oninput={(e) => (query = e.currentTarget.value)}
      onchange={(e) => {
        const trimmed = e.currentTarget.value.trim();
        query = '';
        if (!trimmed) {
          e.currentTarget.value = value;
          return;
        }
        if (trimmed !== value) onChange(trimmed);
      }}
      {placeholder}
      class="flex-1 min-w-0 rounded-lg border border-white/10 bg-black/35 px-2.5 py-1.5 text-[11px] font-mono text-slate-100 outline-none focus:border-emerald-400/50"
    />
    {#if loadModels}
      <button
        type="button"
        onclick={toggle}
        aria-label="Models that {providerName} lists"
        title="Models that {providerName} lists"
        class="rounded-lg bg-white/10 hover:bg-emerald-500/25 px-1.5 py-1.5 text-slate-200 cursor-pointer"
      >
        <ChevronDown class="w-3.5 h-3.5 transition-transform {open ? 'rotate-180' : ''}" />
      </button>
    {/if}
  </div>

  {#if open}
    <div
      role="listbox"
      class="absolute left-0 right-0 top-full mt-1 z-50 max-h-[196px] overflow-y-auto hud-scroll rounded-xl border border-white/15 bg-[#0e1118]/95 backdrop-blur-2xl p-1 shadow-2xl"
    >
      {#if loading}
        <p class="px-2.5 py-1.5 text-[11px] text-slate-400">Loading {providerName} models...</p>
      {:else if loadError}
        <p class="px-2.5 py-1.5 text-[11px] text-rose-300 break-words">{loadError}</p>
      {:else if models !== null && models.length === 0}
        <p class="px-2.5 py-1.5 text-[11px] text-slate-400">{emptyText || `${providerName} listed no chat models.`}</p>
      {:else if shown.length === 0}
        <p class="px-2.5 py-1.5 text-[11px] text-slate-400">No listed model contains "{query.trim()}".</p>
      {:else}
        {#each shown as id (id)}
          <button
            type="button"
            role="option"
            aria-selected={id === value}
            onmousedown={(e) => e.preventDefault()}
            onclick={() => pick(id)}
            class="w-full rounded-lg px-2.5 py-1.5 text-left text-[11px] font-mono break-all transition-colors cursor-pointer {id === value
              ? 'bg-emerald-500/15 text-emerald-200'
              : 'text-slate-200 hover:bg-white/10'}"
          >
            {id}
          </button>
        {/each}
      {/if}
    </div>
  {/if}

  {#if notListed}
    <p data-testid="model-not-listed" class="text-[10px] text-amber-300 break-words">
      {value} is not in the model list of {providerName}. Requests can fail.
    </p>
  {/if}
</div>
