<script lang="ts">
  import { ChevronDown, Check } from 'lucide-svelte';

  export interface DropdownOption {
    id: string;
    label: string;
    shortLabel?: string;
    description?: string;
  }

  interface Props {
    value: string;
    options: readonly DropdownOption[];
    compact?: boolean;
    onSelect: (id: string) => void;
    onOpenChange?: (open: boolean) => void;
  }

  let { value, options, compact = true, onSelect, onOpenChange }: Props = $props();
  let open = $state(false);

  const selected = $derived(options.find((o) => o.id === value) ?? options[0]);

  function setOpen(next: boolean) {
    if (open === next) return;
    open = next;
    onOpenChange?.(next);
  }

  function handlePick(id: string) {
    onSelect(id);
    setOpen(false);
  }
</script>

<div class="relative inline-block text-left" data-no-drag data-tauri-drag-region="false">
  <button
    type="button"
    onclick={() => setOpen(!open)}
    class="inline-flex items-center gap-1 rounded-md px-2 py-1 text-[11px] font-medium text-slate-200 hover:bg-white/10 transition-colors cursor-pointer"
  >
    <span class="truncate max-w-[84px]">
      {compact ? (selected?.shortLabel ?? selected?.label) : selected?.label}
    </span>
    <ChevronDown class="w-3 h-3 text-slate-400 transition-transform {open ? 'rotate-180' : ''}" />
  </button>

  {#if open}
    <button
      type="button"
      aria-label="Close menu"
      onclick={() => setOpen(false)}
      class="fixed inset-0 z-40 bg-transparent cursor-default"
    ></button>
    <div
      role="listbox"
      class="absolute left-0 mt-1.5 z-50 min-w-[196px] max-h-[250px] overflow-y-auto hud-scroll rounded-xl border border-white/15 bg-[#0e1118]/95 backdrop-blur-2xl p-1 shadow-2xl"
    >
      {#each options as option (option.id)}
        <button
          type="button"
          role="option"
          aria-selected={option.id === value}
          onclick={() => handlePick(option.id)}
          class="w-full flex items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-[11px] transition-colors cursor-pointer {option.id === value
            ? 'bg-emerald-500/15 text-emerald-200'
            : 'text-slate-200 hover:bg-white/10'}"
        >
          <span class="flex flex-col">
            <span class="font-medium">{option.label}</span>
            {#if option.description}
              <span class="text-[10px] text-slate-400 leading-tight">{option.description}</span>
            {/if}
          </span>
          {#if option.id === value}
            <Check class="w-3.5 h-3.5 text-emerald-400 shrink-0" />
          {/if}
        </button>
      {/each}
    </div>
  {/if}
</div>
