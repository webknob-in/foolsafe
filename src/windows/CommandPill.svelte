<script lang="ts">
  import { onDestroy } from 'svelte';
  import {
    AlertCircle,
    Camera,
    Crop,
    EyeOff,
    GripVertical,
    Info,
    MessageSquare,
    MicOff,
    MousePointerClick,
    Settings,
    Shield,
    X,
  } from 'lucide-svelte';
  import DropdownMenu from '../components/DropdownMenu.svelte';
  import { BUILTIN_SKILLS, CODING_LANGUAGES, findSkill } from '../lib/catalog';
  import { handleDragRegionMouseDown } from '../lib/drag';
  import { errorNeedsSettingsAction } from '../lib/readiness';
  import type { AppSettings, AppUpdateState, AudioSourceMode, StealthStatus } from '../lib/types';

  interface Props {
    settings: AppSettings;
    stealth: StealthStatus;
    listening: boolean;
    answerOpen: boolean;
    voiceBlockedReason?: string | null;
    aiBlockedReason?: string | null;
    fileDragActive?: boolean;
    dropFeedback?: string | null;
    collapsePopoversTick?: number;
    updateState?: AppUpdateState | null;
    onSnap: () => void;
    onSnip: () => void;
    onToggleMic: () => void;
    onCycleAudioMode: (mode: AudioSourceMode) => void;
    onSelectSkill: (skillId: string) => void;
    onSelectLanguage: (langId: string) => void;
    onToggleAnswer: () => void;
    onToggleClickThrough: () => void;
    onOpenSettings: () => void;
    onOpenUpdateSettings?: () => void;
    onHideAll: () => void;
    onPopoverStateChange: (open: boolean) => void;
    onDismissFeedback?: () => void;
  }

  let {
    settings,
    stealth,
    listening,
    answerOpen,
    voiceBlockedReason = null,
    aiBlockedReason = null,
    fileDragActive = false,
    dropFeedback = null,
    collapsePopoversTick = 0,
    updateState = null,
    onSnap,
    onSnip,
    onToggleMic,
    onCycleAudioMode,
    onSelectSkill,
    onSelectLanguage,
    onToggleAnswer,
    onToggleClickThrough,
    onOpenSettings,
    onOpenUpdateSettings = onOpenSettings,
    onHideAll,
    onPopoverStateChange,
    onDismissFeedback = () => {},
  }: Props = $props();

  let skillMenuOpen = $state(false);
  let langMenuOpen = $state(false);
  let manualCollapseCount = $state(0);
  let leaveCollapseTimer: ReturnType<typeof setTimeout> | null = null;
  let lastNotifiedPopoverOpen = false;
  const effectiveCollapseSignal = $derived(collapsePopoversTick + manualCollapseCount);

  const activeSkillMeta = $derived(findSkill(settings.activeSkill));
  const hasUpdateNotice = $derived(
    updateState?.status === 'available' ||
      updateState?.status === 'downloading' ||
      updateState?.status === 'installing'
  );
  const updateTooltip = $derived(
    updateState?.status === 'downloading'
      ? `Downloading update v${updateState.availableVersion ?? ''} (${updateState.percent}%). Click to open Settings`
      : updateState?.status === 'installing'
        ? `Installing update v${updateState.availableVersion ?? ''}...`
        : `New version v${updateState?.availableVersion ?? ''} available. Check Settings`
  );
  const surfaceStyle = $derived(
    settings.stealth.opaqueMode
      ? ''
      : `background: rgba(19, 19, 19, ${Math.max(0.35, Math.min(0.98, settings.stealth.opacity)).toFixed(2)});`
  );

  function notifyPopover(open: boolean) {
    if (open === lastNotifiedPopoverOpen) return;
    lastNotifiedPopoverOpen = open;
    onPopoverStateChange(open);
  }

  onDestroy(() => {
    cancelLeaveCollapse();
  });

  function cancelLeaveCollapse() {
    if (leaveCollapseTimer) {
      clearTimeout(leaveCollapseTimer);
      leaveCollapseTimer = null;
    }
  }

  function collapseAllMenus() {
    cancelLeaveCollapse();
    if (skillMenuOpen || langMenuOpen) {
      manualCollapseCount += 1;
      skillMenuOpen = false;
      langMenuOpen = false;
      notifyPopover(false);
    }
  }

  function scheduleLeaveCollapse() {
    if (!skillMenuOpen && !langMenuOpen) return;
    cancelLeaveCollapse();
    leaveCollapseTimer = setTimeout(() => {
      collapseAllMenus();
    }, 120);
  }

  function updatePopoverHeight(which: 'skill' | 'lang', open: boolean) {
    cancelLeaveCollapse();
    if (which === 'skill') skillMenuOpen = open;
    else langMenuOpen = open;
    notifyPopover(skillMenuOpen || langMenuOpen);
  }

  function nextAudioMode() {
    const order: AudioSourceMode[] = ['dual', 'loopback', 'mic'];
    const idx = order.indexOf(settings.audioSourceMode);
    onCycleAudioMode(order[(idx + 1) % order.length]);
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="w-full h-full flex flex-col items-stretch p-1 font-ui"
  onmouseenter={cancelLeaveCollapse}
  onmouseleave={scheduleLeaveCollapse}
  onpointerdown={(e) => {
    // Clicking invisible transparent padding below/around open dropdown immediately restores compact height.
    if (e.target === e.currentTarget) {
      collapseAllMenus();
    }
  }}
>
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    onmousedown={handleDragRegionMouseDown}
    class="ob-surface h-[40px] w-full rounded-window pl-1 pr-1 flex items-center justify-between gap-0.5 text-on-surface select-none cursor-grab active:cursor-grabbing {settings.stealth.opaqueMode ? 'opaque-mode' : ''} {fileDragActive ? 'ring-1 ring-secondary/70' : ''}"
    style={surfaceStyle}
  >
    <!-- Drag grip + stealth status dot -->
    <div
      class="flex items-center gap-1 pl-0.5 pr-1 py-1 cursor-grab active:cursor-grabbing shrink-0"
      title={dropFeedback ?? stealth.summary}
    >
      <GripVertical class="w-3.5 h-3.5 text-on-surface-variant/60 pointer-events-none" />
      <span
        class="h-2 w-2 rounded-full pointer-events-none transition-colors {settings.stealth.clickThrough
          ? 'bg-caution'
          : stealth.captureExcluded
            ? 'bg-secondary'
            : 'bg-error'}"
      ></span>
    </div>

    <!-- Capture: Snap | Snip -->
    <div
      class="inline-flex h-7 items-center rounded-full border border-outline-variant bg-surface-container-low divide-x divide-outline-variant overflow-hidden shrink-0"
    >
      <button
        type="button"
        aria-disabled={Boolean(aiBlockedReason)}
        onclick={() => {
          collapseAllMenus();
          onSnap();
        }}
        class="inline-flex h-full items-center gap-1.5 pl-2 pr-1.5 text-label-md transition-colors duration-[120ms] ease-state {aiBlockedReason
          ? 'opacity-60 text-error cursor-not-allowed hover:bg-error-container'
          : 'text-on-surface hover:bg-surface-container-high cursor-pointer'}"
        title={aiBlockedReason ?? 'Snap screen & solve (Ctrl+Shift+S)'}
      >
        <Camera class="w-3.5 h-3.5 {aiBlockedReason ? 'text-error' : 'text-on-surface-variant'}" />
        <span>Snap</span>
      </button>

      <button
        type="button"
        aria-disabled={Boolean(aiBlockedReason)}
        onclick={() => {
          collapseAllMenus();
          onSnip();
        }}
        class="inline-flex h-full items-center justify-center pl-1.5 pr-2 transition-colors duration-[120ms] ease-state {aiBlockedReason
          ? 'opacity-60 text-error cursor-not-allowed hover:bg-error-container'
          : 'text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface cursor-pointer'}"
        title={aiBlockedReason ?? 'Select region snip (Ctrl+Shift+A)'}
      >
        <Crop class="w-3.5 h-3.5" />
      </button>
    </div>

    <span class="h-4 w-px bg-outline-variant shrink-0" aria-hidden="true"></span>

    <!-- Listening + audio source -->
    <div class="flex items-center gap-1 shrink-0">
      <button
        type="button"
        aria-disabled={Boolean(!listening && voiceBlockedReason)}
        aria-pressed={listening}
        onclick={() => {
          collapseAllMenus();
          onToggleMic();
        }}
        class="relative inline-flex h-7 items-center gap-1.5 rounded-ctl border px-2 text-label-md transition-colors duration-[120ms] ease-state {listening
          ? 'border-secondary/40 bg-secondary-container/50 text-on-secondary-container cursor-pointer'
          : voiceBlockedReason
            ? 'opacity-70 border-error/30 bg-error-container text-error cursor-not-allowed'
            : 'border-transparent text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface cursor-pointer'}"
        title={!listening && voiceBlockedReason
          ? voiceBlockedReason
          : 'Toggle real-time speech listening (Alt+R)'}
      >
        {#if listening}
          <span class="h-1.5 w-1.5 rounded-full bg-secondary led-pulse"></span>
          <span class="font-code text-mono-xs">LIVE</span>
        {:else if voiceBlockedReason}
          <MicOff class="w-3.5 h-3.5" />
          <span class="h-1.5 w-1.5 rounded-full bg-error"></span>
        {:else}
          <MicOff class="w-3.5 h-3.5" />
        {/if}
      </button>

      <button
        type="button"
        onclick={() => {
          collapseAllMenus();
          nextAudioMode();
        }}
        class="inline-flex h-6 items-center rounded-chip border border-outline-variant bg-surface-container px-1.5 font-code text-mono-xs uppercase text-on-surface-variant hover:text-on-surface hover:bg-surface-container-high transition-colors duration-[120ms] ease-state cursor-pointer"
        title="Audio channel mode: Dual / Loopback / Mic"
      >
        {settings.audioSourceMode === 'dual'
          ? 'DUAL'
          : settings.audioSourceMode === 'loopback'
            ? 'SYS'
            : 'MIC'}
      </button>
    </div>

    <span class="h-4 w-px bg-outline-variant shrink-0" aria-hidden="true"></span>

    <!-- In-DOM skill and language menus (a native <select> popup would show in screen capture) -->
    <div class="flex items-center gap-0.5">
      <DropdownMenu
        variant="obsidian"
        value={settings.activeSkill}
        maxHeightClass="max-h-[172px]"
        collapseSignal={effectiveCollapseSignal}
        options={BUILTIN_SKILLS.map((s) => ({
          id: s.id,
          label: s.name,
          shortLabel: s.shortLabel,
          description: s.description,
        }))}
        onSelect={onSelectSkill}
        onOpenChange={(open) => updatePopoverHeight('skill', open)}
      />

      {#if activeSkillMeta.requiresCodeLanguage !== false}
        <DropdownMenu
          variant="obsidian"
          value={settings.codingLanguage}
          align="right"
          maxHeightClass="max-h-[172px]"
          collapseSignal={effectiveCollapseSignal}
          options={CODING_LANGUAGES.map((l) => ({
            id: l.id,
            label: l.label,
            shortLabel: l.shortLabel,
          }))}
          onSelect={onSelectLanguage}
          onOpenChange={(open) => updatePopoverHeight('lang', open)}
        />
      {/if}
    </div>

    <span class="h-4 w-px bg-outline-variant shrink-0" aria-hidden="true"></span>

    <!-- Window controls -->
    <div class="flex items-center gap-0.5 shrink-0">
      <button
        type="button"
        aria-pressed={answerOpen}
        onclick={() => {
          collapseAllMenus();
          onToggleAnswer();
        }}
        class="inline-flex h-7 w-7 items-center justify-center rounded-ctl transition-colors duration-[120ms] ease-state cursor-pointer {answerOpen
          ? 'bg-surface-container-high text-on-surface'
          : 'text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface'}"
        title="Open Answer & Chat window (Ctrl+Shift+C)"
      >
        <MessageSquare class="w-3.5 h-3.5" />
      </button>

      {#if hasUpdateNotice}
        <button
          type="button"
          onclick={() => {
            collapseAllMenus();
            onOpenUpdateSettings();
          }}
          class="relative inline-flex h-7 w-7 items-center justify-center rounded-ctl border border-secondary/30 bg-secondary-container/30 text-secondary hover:bg-secondary-container/50 transition-colors duration-[120ms] ease-state cursor-pointer"
          title={updateTooltip}
        >
          <Info class="w-3.5 h-3.5" />
          <span class="absolute top-1 right-1 h-1.5 w-1.5 rounded-full bg-secondary led-pulse"></span>
        </button>
      {/if}

      <button
        type="button"
        onclick={() => {
          collapseAllMenus();
          onOpenSettings();
        }}
        class="inline-flex h-7 w-7 items-center justify-center rounded-ctl text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface transition-colors duration-[120ms] ease-state cursor-pointer"
        title="Settings & API Keys (Ctrl+,)"
      >
        {#if stealth.captureExcluded}
          <Settings class="w-3.5 h-3.5" />
        {:else}
          <Shield class="w-3.5 h-3.5 text-error" />
        {/if}
      </button>

      <span class="h-3.5 w-px bg-outline-variant mx-0.5 shrink-0" aria-hidden="true"></span>

      <button
        type="button"
        aria-pressed={settings.stealth.clickThrough}
        onclick={() => {
          collapseAllMenus();
          onToggleClickThrough();
        }}
        class="inline-flex h-7 w-7 items-center justify-center rounded-ctl transition-colors duration-[120ms] ease-state cursor-pointer {settings.stealth.clickThrough
          ? 'bg-caution/15 text-caution'
          : 'text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface'}"
        title="Click through overlay: clicks pass through Toolbar & Answer Box (Alt+A)"
      >
        <MousePointerClick class="w-3.5 h-3.5" />
      </button>

      <button
        type="button"
        onclick={() => {
          collapseAllMenus();
          onHideAll();
        }}
        class="inline-flex h-7 w-7 items-center justify-center rounded-ctl text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface transition-colors duration-[120ms] ease-state cursor-pointer"
        title="Hide OpenCluely (Ctrl+Shift+V · Panic clear Ctrl+Alt+Q)"
      >
        <EyeOff class="w-3.5 h-3.5" />
      </button>
    </div>
  </div>
  {#if dropFeedback && !skillMenuOpen && !langMenuOpen}
    <div
      role="alert"
      class="mx-auto mt-1 max-w-[548px] flex items-center gap-1.5 rounded-ctl border border-error/35 bg-error-container px-2.5 py-1 text-label-md text-error"
    >
      <AlertCircle class="w-3.5 h-3.5 shrink-0" />
      <span class="truncate" title={dropFeedback}>{dropFeedback}</span>
      {#if errorNeedsSettingsAction(dropFeedback)}
        <button
          type="button"
          onclick={() => {
            onDismissFeedback();
            onOpenSettings();
          }}
          class="shrink-0 rounded-chip border border-outline-variant bg-surface-container-high px-1.5 py-0.5 text-[11px] font-medium text-on-surface hover:bg-surface-bright cursor-pointer"
        >
          Set in Settings
        </button>
      {/if}
      <button
        type="button"
        onclick={onDismissFeedback}
        class="shrink-0 rounded-chip p-0.5 text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface cursor-pointer"
        title="Dismiss error"
      >
        <X class="w-3 h-3" />
      </button>
    </div>
  {/if}
</div>
