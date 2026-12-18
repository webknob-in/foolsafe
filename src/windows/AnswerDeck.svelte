<script lang="ts">
  import { untrack } from 'svelte';
  import {
    AlertCircle,
    ArrowUp,
    AudioLines,
    ChevronLeft,
    ChevronRight,
    Clipboard,
    Code2,
    GripHorizontal,
    Keyboard,
    Loader2,
    Mic,
    MicOff,
    PanelRightClose,
    PanelRightOpen,
    Pause,
    Play,
    Plus,
    Settings,
    Sparkles,
    Square,
    Trash2,
    X,
  } from 'lucide-svelte';
  import { skillUsesCodeSidebar } from '../lib/catalog';
  import { handleDragRegionMouseDown } from '../lib/drag';
  import { renderAssistantMarkdown, type RenderedMarkdown } from '../lib/markdown';
  import { errorNeedsSettingsAction } from '../lib/readiness';
  import { stripReasoningTags } from '../lib/sanitizer';
  import type { AnswerEntry, AppSettings, ChatSession, TranscriptLine, TyperStatusPayload } from '../lib/types';

  interface Props {
    settings: AppSettings;
    sessions?: ChatSession[];
    activeSessionId?: string;
    entries: AnswerEntry[];
    activeIndex: number;
    liveTranscript: TranscriptLine | null;
    listening?: boolean;
    voiceBlockedReason?: string | null;
    aiBlockedReason?: string | null;
    typerStatus?: TyperStatusPayload;
    focusFollowupTick?: number;
    panicWipeTick?: number;
    fileDragActive?: boolean;
    dropFeedback?: string | null;
    onDismissFeedback?: () => void;
    onSelectSession?: (sessionId: string) => void;
    onCreateSession?: () => void;
    onDeleteSession?: (sessionId: string) => void;
    onChangeIndex: (index: number) => void;
    onSubmitFollowUp: (prompt: string) => void;
    onSolveTranscript: (text: string) => void;
    onToggleMic?: () => void;
    onOpenSettings?: () => void;
    onOpenUrl?: (url: string) => void;
    onCopyText: (text: string) => void;
    onAutoTypeText: (text: string) => void;
    onStartTapType?: (text: string) => void;
    onPauseAutoType?: () => void;
    onResumeAutoType?: () => void;
    onStopAutoType?: () => void;
    onClearHistory: () => void;
    onClose: () => void;
    onInputFocusChange: (focused: boolean) => void;
  }

  let {
    settings,
    sessions = [],
    activeSessionId = '',
    entries,
    activeIndex,
    liveTranscript,
    listening = false,
    voiceBlockedReason = null,
    aiBlockedReason = null,
    typerStatus = { state: 'idle', typedChars: 0, totalChars: 0 },
    focusFollowupTick = 0,
    panicWipeTick = 0,
    fileDragActive = false,
    dropFeedback = null,
    onDismissFeedback = () => {},
    onSelectSession,
    onCreateSession,
    onDeleteSession,
    onChangeIndex,
    onSubmitFollowUp,
    onSolveTranscript,
    onToggleMic,
    onOpenSettings,
    onCopyText,
    onAutoTypeText,
    onStartTapType,
    onPauseAutoType,
    onResumeAutoType,
    onStopAutoType,
    onClearHistory,
    onClose,
    onInputFocusChange,
  }: Props = $props();

  let followUp = $state('');
  let copiedFeedback = $state(false);
  let sidebarCopied = $state(false);
  let showCodeSidebar = $state(true);
  // Only the interview coding modes (DSA, Web Dev) move code to the sidebar; the rest show it inline.
  const sidebarAllowed = $derived(skillUsesCodeSidebar(settings.activeSkill));
  const sidebarOn = $derived(showCodeSidebar && sidebarAllowed);
  let selectedSnippetIndex = $state(0);
  let tapSnippetKey = $state<string | null>(null);
  let followUpInput = $state<HTMLInputElement | null>(null);
  let scrollContainer = $state<HTMLDivElement | null>(null);
  let lastDictatedId = '';
  let lastSnippetCount = 0;
  let lastFocusTick = 0;
  let lastPanicTick = 0;

  const effectiveSessions = $derived(
    sessions.length > 0
      ? sessions
      : [{ id: activeSessionId || 'default-chat', title: 'Chat 1', createdAt: 0, updatedAt: 0, entries }]
  );
  const activeSessionIndex = $derived.by(() => {
    const idx = effectiveSessions.findIndex((s) => s.id === activeSessionId);
    return idx >= 0 ? idx : Math.max(0, effectiveSessions.length - 1);
  });
  const activeChat = $derived(effectiveSessions[activeSessionIndex] ?? effectiveSessions[0]);

  const latestEntry = $derived(entries[activeIndex] ?? entries[entries.length - 1] ?? null);
  // Rendered markdown per entry. Only the entry whose text or sidebar mode changed is parsed
  // again, so a stream re-renders one answer per frame instead of the whole chat.
  type RenderCacheItem = { content: string; strip: boolean; cleanedText: string; rendered: RenderedMarkdown };
  const renderCache = new Map<string, RenderCacheItem>();

  const renderedEntries = $derived.by(() => {
    const strip = sidebarOn;
    const seen = new Set<string>();
    const out = entries.map((entry) => {
      seen.add(entry.id);
      let item = renderCache.get(entry.id);
      if (!item || item.content !== entry.content || item.strip !== strip) {
        const cleanedText = stripReasoningTags(entry.content);
        item = {
          content: entry.content,
          strip,
          cleanedText,
          rendered: renderAssistantMarkdown(cleanedText, { stripCodeBlocksToSidebar: strip }),
        };
        renderCache.set(entry.id, item);
      }
      return { entry, cleanedText: item.cleanedText, rendered: item.rendered };
    });
    for (const id of renderCache.keys()) {
      if (!seen.has(id)) renderCache.delete(id);
    }
    return out;
  });
  const latestRendered = $derived(renderedEntries[renderedEntries.length - 1] ?? null);

  const allCodeSnippets = $derived.by(() => {
    const out: { key: string; index: number; language: string; code: string; source: AnswerEntry['source'] }[] = [];
    for (let eIdx = 0; eIdx < renderedEntries.length; eIdx++) {
      const item = renderedEntries[eIdx];
      for (let bIdx = 0; bIdx < item.rendered.codeBlocks.length; bIdx++) {
        const block = item.rendered.codeBlocks[bIdx];
        out.push({
          key: `${item.entry.id}-${bIdx}`,
          index: out.length,
          language: block.language || settings.codingLanguage || 'code',
          code: block.code,
          source: item.entry.source,
        });
      }
    }
    return out;
  });

  const activeSnippet = $derived(
    allCodeSnippets[selectedSnippetIndex] ?? allCodeSnippets[allCodeSnippets.length - 1] ?? null
  );

  // Auto-select latest snippet and ensure sidebar reveals when new code arrives (unless user pinned Tap mode).
  $effect(() => {
    const count = allCodeSnippets.length;
    if (count > lastSnippetCount) {
      if (typerStatus.state !== 'tap') {
        selectedSnippetIndex = count - 1;
      }
      if (untrack(() => sidebarAllowed && !showCodeSidebar)) {
        showCodeSidebar = true;
      }
    } else if (selectedSnippetIndex >= count && count > 0) {
      selectedSnippetIndex = count - 1;
    }
    lastSnippetCount = count;
  });

  $effect(() => {
    if (typerStatus.state !== 'tap') {
      tapSnippetKey = null;
    } else if (tapSnippetKey === null && activeSnippet) {
      tapSnippetKey = activeSnippet.key;
    }
  });

  $effect(() => {
    if (focusFollowupTick > lastFocusTick) {
      lastFocusTick = focusFollowupTick;
      followUpInput?.focus();
    }
  });

  $effect(() => {
    if (panicWipeTick > lastPanicTick) {
      lastPanicTick = panicWipeTick;
      followUp = '';
      tapSnippetKey = null;
      selectedSnippetIndex = 0;
    }
  });

  const surfaceStyle = $derived(
    settings.stealth.opaqueMode
      ? ''
      : `background: rgba(19, 19, 19, ${Math.max(0.35, Math.min(0.98, settings.stealth.opacity)).toFixed(2)});`
  );

  // Append finalized microphone speech into the chat input box for effortless voice follow-ups.
  $effect(() => {
    const line = liveTranscript;
    if (!line || !line.isFinal || line.speaker !== 'you') return;
    if (line.id === lastDictatedId) return;
    lastDictatedId = line.id;
    const spoken = line.text.trim();
    if (!spoken) return;
    followUp = followUp.trim() ? `${followUp.trim()} ${spoken}` : spoken;
  });

  // Auto-scroll as answers arrive or stream, but only while the view is at the bottom, so
  // scrolling up to read is not undone by the next chunk. A new entry always scrolls.
  let stickToBottom = true;
  let lastEntryCount = 0;
  function handleThreadScroll() {
    if (!scrollContainer) return;
    const gap = scrollContainer.scrollHeight - scrollContainer.scrollTop - scrollContainer.clientHeight;
    stickToBottom = gap < 48;
  }
  $effect(() => {
    const count = entries.length;
    void latestEntry?.content.length;
    if (!scrollContainer) return;
    if (count !== lastEntryCount) {
      lastEntryCount = count;
      stickToBottom = true;
    }
    if (stickToBottom) {
      scrollContainer.scrollTop = scrollContainer.scrollHeight;
    }
  });

  function handleBodyClick(event: MouseEvent) {
    const target = event.target as HTMLElement | null;
    const btn = target?.closest('button[data-action]') as HTMLButtonElement | null;
    if (!btn) return;

    const action = btn.dataset.action;
    const idx = Number(btn.dataset.codeIndex ?? '-1');
    const turnAttr = btn.closest('[data-entry-idx]')?.getAttribute('data-entry-idx');
    const entryIdx = turnAttr !== null && turnAttr !== undefined ? Number(turnAttr) : renderedEntries.length - 1;
    const item = renderedEntries[entryIdx] ?? latestRendered;
    const block = item?.rendered.codeBlocks[idx];
    if (!block) return;

    if (action === 'copy-code') {
      onCopyText(block.code);
      btn.textContent = 'Copied';
      setTimeout(() => {
        btn.textContent = 'Copy';
      }, 1200);
    } else if (action === 'type-code') {
      onAutoTypeText(block.code);
    }
  }

  function handleCopyLatest() {
    const text = latestRendered?.cleanedText;
    if (!text) return;
    onCopyText(text);
    copiedFeedback = true;
    setTimeout(() => {
      copiedFeedback = false;
    }, 1200);
  }

  function handleCopySidebarSnippet() {
    if (!activeSnippet) return;
    onCopyText(activeSnippet.code);
    sidebarCopied = true;
    setTimeout(() => {
      sidebarCopied = false;
    }, 1200);
  }

  function submitFollowUp() {
    const text = followUp.trim();
    if (!text) return;
    if (aiBlockedReason) {
      onSubmitFollowUp(text);
      return;
    }
    followUp = '';
    onSubmitFollowUp(text);
  }

  function handleKeyDown(e: KeyboardEvent) {
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      submitFollowUp();
    }
  }

  function sourceBadgeLabel(source: AnswerEntry['source']): string {
    switch (source) {
      case 'snip':
        return 'Snip';
      case 'screen':
        return 'Screen';
      case 'voice':
        return 'Voice';
      default:
        return 'Chat';
    }
  }

  function errorNeedsSettings(err: string): boolean {
    return errorNeedsSettingsAction(err);
  }
</script>

<div class="w-full h-full p-1 font-ui">
  <div
    class="ob-surface @container relative w-full h-full rounded-window flex flex-col overflow-hidden text-on-surface {settings.stealth.opaqueMode ? 'opaque-mode' : ''} {fileDragActive ? 'ring-1 ring-secondary/70' : ''}"
    style={surfaceStyle}
  >
    <!-- Header -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      onmousedown={handleDragRegionMouseDown}
      class="h-10 pl-2.5 pr-1.5 border-b border-outline-variant bg-surface-container-low/70 flex items-center justify-between gap-2 shrink-0 select-none cursor-grab active:cursor-grabbing"
    >
      <div class="flex items-center gap-2 min-w-0">
        <GripHorizontal class="w-3.5 h-3.5 text-on-surface-variant/60 shrink-0 pointer-events-none" />

        <div class="flex h-7 items-center rounded-ctl border border-outline-variant bg-surface-container p-0.5 shrink-0">
          <button
            type="button"
            disabled={activeSessionIndex <= 0}
            onclick={() => {
              const prev = effectiveSessions[activeSessionIndex - 1];
              if (prev) {
                selectedSnippetIndex = 0;
                onSelectSession?.(prev.id);
              }
            }}
            class="inline-flex h-6 w-6 items-center justify-center rounded-chip text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface disabled:opacity-30 disabled:hover:bg-transparent cursor-pointer"
            title="Previous saved chat"
          >
            <ChevronLeft class="w-3.5 h-3.5" />
          </button>
          <span
            class="px-1 font-code text-mono-xs tabular-nums text-on-surface max-w-[115px] truncate"
            title={`${activeChat?.title ?? 'Chat'} (${activeSessionIndex + 1} of ${effectiveSessions.length})`}
          >
            {activeSessionIndex + 1}/{effectiveSessions.length} · {activeChat?.title ?? 'Chat'}
          </span>
          <button
            type="button"
            disabled={activeSessionIndex >= effectiveSessions.length - 1}
            onclick={() => {
              const next = effectiveSessions[activeSessionIndex + 1];
              if (next) {
                selectedSnippetIndex = 0;
                onSelectSession?.(next.id);
              }
            }}
            class="inline-flex h-6 w-6 items-center justify-center rounded-chip text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface disabled:opacity-30 disabled:hover:bg-transparent cursor-pointer"
            title="Next saved chat"
          >
            <ChevronRight class="w-3.5 h-3.5" />
          </button>
        </div>

        <span class="font-code text-mono-xs tabular-nums truncate text-on-surface-variant pointer-events-none hidden @min-[600px]:inline">
          {#if latestEntry}
            {latestEntry.model ?? latestEntry.provider ?? 'Working...'}
            {#if latestEntry.latencyMs}
              <span> · {latestEntry.latencyMs}ms</span>
            {/if}
            {#if latestEntry.ocrElapsedMs}
              <span> · {latestEntry.ocrElapsedMs}ms read</span>
            {/if}
          {/if}
        </span>
      </div>

      <div class="flex items-center gap-0.5 shrink-0">
        {#if sidebarAllowed && allCodeSnippets.length > 0}
          <button
            type="button"
            aria-pressed={showCodeSidebar}
            onclick={() => (showCodeSidebar = !showCodeSidebar)}
            class="mr-0.5 inline-flex h-7 items-center gap-1 rounded-ctl border px-2 text-label-md transition-colors duration-[120ms] ease-state cursor-pointer {showCodeSidebar
              ? 'border-outline bg-surface-container-high text-on-surface'
              : 'border-outline-variant bg-surface-container text-on-surface-variant hover:text-on-surface'}"
            title="Show/hide extracted code snippets sidebar"
          >
            {#if showCodeSidebar}
              <PanelRightClose class="w-3.5 h-3.5" />
            {:else}
              <PanelRightOpen class="w-3.5 h-3.5" />
            {/if}
            <span>Code ({allCodeSnippets.length})</span>
          </button>
        {/if}

        <button
          type="button"
          onclick={handleCopyLatest}
          disabled={!latestRendered?.cleanedText}
          class="inline-flex h-7 w-7 items-center justify-center rounded-ctl text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface disabled:opacity-30 disabled:hover:bg-transparent transition-colors duration-[120ms] ease-state cursor-pointer"
          title="Copy latest full answer"
        >
          {#if copiedFeedback}
            <span class="font-code text-mono-xs text-secondary">OK</span>
          {:else}
            <Clipboard class="w-3.5 h-3.5" />
          {/if}
        </button>

        {#if typerStatus.state === 'countdown' || typerStatus.state === 'typing' || typerStatus.state === 'paused' || typerStatus.state === 'tap'}
          <div class="flex h-7 items-center gap-0.5 rounded-ctl border px-1 {typerStatus.state === 'countdown'
            ? 'border-outline bg-surface-container-high'
            : typerStatus.state === 'tap' || typerStatus.state === 'paused'
              ? 'border-caution/35 bg-caution/10'
              : 'border-secondary/35 bg-secondary-container/40'}">
            <span class="font-code text-mono-xs tabular-nums px-1 {typerStatus.state === 'countdown'
              ? 'text-on-surface led-pulse'
              : typerStatus.state === 'tap' || typerStatus.state === 'paused'
                ? 'text-caution'
                : 'text-on-secondary-container'}">
              {typerStatus.state === 'countdown'
                ? `Starting in ${typerStatus.remainingSecs ?? 0}s`
                : typerStatus.state === 'tap'
                  ? `Tap ${typerStatus.typedChars}/${typerStatus.totalChars}`
                  : typerStatus.state === 'paused'
                    ? 'Paused'
                    : `${typerStatus.typedChars}/${typerStatus.totalChars}`}
            </span>
            {#if typerStatus.state === 'countdown'}
              <button
                type="button"
                onclick={() => onResumeAutoType?.()}
                class="inline-flex h-5 w-5 items-center justify-center rounded-chip text-secondary hover:bg-secondary-container/50 cursor-pointer"
                title="Start typing immediately"
              >
                <Play class="w-3.5 h-3.5" />
              </button>
            {:else if typerStatus.state === 'paused'}
              <button
                type="button"
                onclick={() => onResumeAutoType?.()}
                class="inline-flex h-5 w-5 items-center justify-center rounded-chip text-secondary hover:bg-secondary-container/50 cursor-pointer"
                title="Resume auto-typing (Play)"
              >
                <Play class="w-3.5 h-3.5" />
              </button>
            {:else if typerStatus.state === 'typing'}
              <button
                type="button"
                onclick={() => onPauseAutoType?.()}
                class="inline-flex h-5 w-5 items-center justify-center rounded-chip text-caution hover:bg-caution/15 cursor-pointer"
                title="Pause auto-typing"
              >
                <Pause class="w-3.5 h-3.5" />
              </button>
            {/if}
            <button
              type="button"
              onclick={() => onStopAutoType?.()}
              class="inline-flex h-5 w-5 items-center justify-center rounded-chip text-error hover:bg-error-container cursor-pointer"
              title="End auto-typing (Esc)"
            >
              <Square class="w-3 h-3" />
            </button>
          </div>
        {:else if activeSnippet}
          <button
            type="button"
            onclick={() => onAutoTypeText(activeSnippet.code)}
            class="inline-flex h-7 w-7 items-center justify-center rounded-ctl text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface transition-colors duration-[120ms] ease-state cursor-pointer"
            title={settings.typerDelaySecs > 0
              ? `Auto-type selected code after ${settings.typerDelaySecs}s countdown (Esc cancels)`
              : 'Auto-type selected code into your active editor (Esc stops)'}
          >
            <Keyboard class="w-3.5 h-3.5" />
          </button>
        {/if}

        <button
          type="button"
          onclick={() => {
            onChangeIndex(0);
            selectedSnippetIndex = 0;
            if (onCreateSession) {
              onCreateSession();
            } else {
              onClearHistory();
            }
          }}
          class="mx-0.5 inline-flex h-7 items-center gap-1 rounded-ctl border border-outline-variant bg-surface-container px-2 text-label-md text-on-surface hover:bg-surface-container-high transition-colors duration-[120ms] ease-state cursor-pointer"
          title="Start a new saved chat (previous chats remain accessible via < >)"
        >
          <Plus class="w-3.5 h-3.5 text-on-surface-variant" />
          <span class="hidden @min-[600px]:inline">New Chat</span>
        </button>

        <button
          type="button"
          disabled={effectiveSessions.length <= 1 && entries.length === 0}
          onclick={() => {
            onChangeIndex(0);
            selectedSnippetIndex = 0;
            if (onDeleteSession && activeChat) {
              onDeleteSession(activeChat.id);
            } else {
              onClearHistory();
            }
          }}
          class="inline-flex h-7 w-7 items-center justify-center rounded-ctl text-on-surface-variant hover:bg-error-container hover:text-error disabled:opacity-30 disabled:hover:bg-transparent disabled:hover:text-on-surface-variant transition-colors duration-[120ms] ease-state cursor-pointer"
          title="Delete active chat"
        >
          <Trash2 class="w-3.5 h-3.5" />
        </button>

        <button
          type="button"
          onclick={onClose}
          class="inline-flex h-7 w-7 items-center justify-center rounded-ctl text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface transition-colors duration-[120ms] ease-state cursor-pointer"
          title="Hide Answer Box"
        >
          <X class="w-3.5 h-3.5" />
        </button>
      </div>
    </div>

    {#if fileDragActive}
      <div class="px-4 py-1.5 bg-secondary-container/40 border-b border-secondary/30 text-label-md text-on-secondary-container text-center shrink-0">
        Drop image or text/code file to solve in this session
      </div>
    {:else if dropFeedback}
      <div
        role="alert"
        class="px-4 py-1.5 bg-error-container border-b border-error/30 text-label-md text-error flex items-center justify-between gap-2 shrink-0"
      >
        <div class="flex items-center gap-1.5 min-w-0">
          <AlertCircle class="w-3.5 h-3.5 shrink-0" />
          <span class="truncate" title={dropFeedback}>{dropFeedback}</span>
        </div>
        <div class="flex items-center gap-1.5 shrink-0">
          {#if onOpenSettings && errorNeedsSettings(dropFeedback)}
            <button
              type="button"
              onclick={() => {
                onDismissFeedback();
                onOpenSettings();
              }}
              class="rounded-chip border border-outline-variant bg-surface-container-high px-2 py-0.5 text-[11px] font-medium text-on-surface hover:bg-surface-bright cursor-pointer"
            >
              Set in Settings
            </button>
          {/if}
          <button
            type="button"
            onclick={onDismissFeedback}
            class="rounded-chip p-0.5 text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface cursor-pointer"
            title="Dismiss"
          >
            <X class="w-3 h-3" />
          </button>
        </div>
      </div>
    {/if}

    <!-- Live transcript strip -->
    {#if listening || liveTranscript}
      <div class="px-4 py-2 border-b border-outline-variant bg-surface/60 flex items-center justify-between gap-2 shrink-0">
        <div class="flex items-center gap-2 min-w-0">
          <AudioLines class="w-3.5 h-3.5 shrink-0 {listening ? 'text-secondary' : 'text-on-surface-variant'}" />
          {#if listening}
            <span class="h-1.5 w-1.5 rounded-full bg-secondary led-pulse shrink-0"></span>
          {/if}
          <span class="font-code text-mono-xs uppercase text-on-surface-variant shrink-0">
            {liveTranscript ? (liveTranscript.speaker === 'you' ? 'You' : 'Speaker') : `Mic · ${settings.audioSourceMode.toUpperCase()}`}
          </span>
          <!-- A live caption keeps its newest words visible: the RTL box cuts the start, <bdi> keeps the text LTR. -->
          <span
            class="truncate text-body-sm {liveTranscript ? 'text-on-surface' : 'text-on-surface-variant'}"
            style={liveTranscript && !liveTranscript.isFinal ? 'direction: rtl; text-align: left;' : undefined}
            title={liveTranscript?.text}
          >
            <bdi>{liveTranscript ? liveTranscript.text : 'Listening for speech... speak or play system audio.'}</bdi>
          </span>
        </div>
        {#if liveTranscript?.isFinal && liveTranscript.text.trim()}
          <button
            type="button"
            aria-disabled={Boolean(aiBlockedReason)}
            onclick={() => onSolveTranscript(liveTranscript.text)}
            class="shrink-0 inline-flex h-6 items-center rounded-full px-2.5 text-label-md transition-colors duration-[120ms] ease-state {aiBlockedReason
              ? 'border border-error/30 bg-error-container text-error opacity-70 cursor-not-allowed'
              : 'bg-on-surface text-on-primary hover:bg-primary cursor-pointer'}"
            title={aiBlockedReason ?? 'Send transcript to AI'}
          >
            Answer
          </button>
        {/if}
      </div>
    {/if}

    <!-- Thread (left) and, in the coding modes, the code sidebar (right) -->
    <div class="flex-1 min-h-0 flex overflow-hidden">
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        bind:this={scrollContainer}
        onclick={handleBodyClick}
        onscroll={handleThreadScroll}
        class="flex-1 min-w-0 overflow-y-auto hud-scroll px-4 py-3 select-text space-y-6"
      >
        {#if renderedEntries.length === 0}
          <div class="h-full flex flex-col items-center justify-center text-center gap-2 px-6">
            <Sparkles class="w-5 h-5 text-on-surface-variant" />
            <p class="text-label-lg text-on-surface">{activeChat?.title ?? 'Chat'} ready</p>
            <p class="text-body-sm text-on-surface-variant max-w-sm text-pretty">
              Saved chats stay stored until you delete them. Switch chats anytime with <kbd class="font-code text-mono-xs px-1 py-px rounded-chip border border-outline-variant bg-surface-container-high text-on-surface">&lt; &gt;</kbd>. Whatever chat is open receives your Screen, Snip, Voice, Drop, and Follow-up questions.
            </p>
          </div>
        {:else}
          {#each renderedEntries as item, idx (item.entry.id)}
            <div data-entry-idx={idx} class="space-y-2.5">
              <div class="flex items-center gap-2 min-w-0">
                <span class="font-code text-mono-xs uppercase text-on-surface-variant shrink-0">
                  {sourceBadgeLabel(item.entry.source)}
                </span>
                {#if item.entry.prompt}
                  <span class="min-w-0 truncate text-label-md text-on-surface-variant" title={item.entry.prompt}>
                    {item.entry.prompt}
                  </span>
                {/if}
                <span class="h-px min-w-4 flex-1 bg-outline-variant" aria-hidden="true"></span>
              </div>

              {#if item.entry.streaming && !item.cleanedText && !item.entry.error}
                <div class="inline-flex items-center gap-2 text-body-sm text-on-surface-variant">
                  <Loader2 class="w-3.5 h-3.5 animate-spin" />
                  <span>Analyzing context & generating answer...</span>
                </div>
              {:else}
                {#if item.rendered.html.trim()}
                  <div class="prose-hud">
                    {@html item.rendered.html}
                  </div>
                {/if}

                {#if sidebarOn && item.rendered.codeBlocks.length > 0}
                  <button
                    type="button"
                    onclick={() => {
                      const firstForTurn = allCodeSnippets.find((s) => s.key === `${item.entry.id}-0`);
                      if (firstForTurn) selectedSnippetIndex = firstForTurn.index;
                    }}
                    class="inline-flex h-7 items-center gap-1.5 rounded-full border border-outline-variant bg-surface-container-low px-3 text-label-md text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface transition-colors duration-[120ms] ease-state cursor-pointer"
                  >
                    <Code2 class="w-3.5 h-3.5" />
                    <span>
                      {item.rendered.codeBlocks.length === 1
                        ? `${item.rendered.codeBlocks[0].language} snippet shown in Code Sidebar →`
                        : `${item.rendered.codeBlocks.length} code snippets shown in Code Sidebar →`}
                    </span>
                  </button>
                {/if}

                {#if item.entry.streaming}
                  <div class="inline-flex items-center gap-1.5 font-code text-mono-xs text-on-surface-variant">
                    <span class="inline-block h-3.5 w-0.5 bg-on-surface caret-blink" aria-hidden="true"></span>
                    <span>streaming</span>
                  </div>
                {/if}
              {/if}

              <!-- Shown below any text that streamed before the error, so a cut answer stays readable. -->
              {#if item.entry.error}
                <div class="rounded-panel border border-error/30 bg-error-container px-3 py-2.5 text-body-sm text-error space-y-2">
                  <div>{item.entry.error}</div>
                  {#if onOpenSettings && errorNeedsSettings(item.entry.error)}
                    <button
                      type="button"
                      onclick={onOpenSettings}
                      class="inline-flex h-7 items-center gap-1.5 rounded-ctl border border-outline-variant bg-surface-container-high px-2.5 text-label-md text-on-surface hover:bg-surface-bright cursor-pointer"
                    >
                      <Settings class="w-3.5 h-3.5 text-on-surface-variant" />
                      Open AI Models & API Keys
                    </button>
                  {/if}
                </div>
              {/if}
            </div>
          {/each}
        {/if}
      </div>

      {#if sidebarOn && allCodeSnippets.length > 0 && activeSnippet}
        <aside class="w-[265px] shrink-0 border-l border-outline-variant bg-surface-container-lowest/60 flex flex-col min-h-0">
          <div class="h-10 px-3 border-b border-outline-variant flex items-center justify-between gap-1.5 shrink-0">
            <div class="inline-flex items-center gap-1.5 font-code text-mono-xs uppercase text-on-surface-variant">
              <Code2 class="w-3.5 h-3.5" />
              <span>Code Sidebar</span>
            </div>
            <div class="flex items-center gap-1">
              <button
                type="button"
                onclick={handleCopySidebarSnippet}
                class="inline-flex h-6 items-center rounded-chip border border-outline-variant bg-surface-container px-2 text-[11px] font-medium text-on-surface hover:bg-surface-container-high cursor-pointer"
                title="Copy snippet to clipboard"
              >
                {sidebarCopied ? 'Copied' : 'Copy'}
              </button>
              <button
                type="button"
                disabled={typerStatus.state !== 'idle'}
                onclick={() => onAutoTypeText(activeSnippet.code)}
                class="inline-flex h-6 items-center rounded-chip bg-on-surface px-2 text-[11px] font-medium text-on-primary hover:bg-primary disabled:opacity-40 cursor-pointer"
                title={settings.typerDelaySecs > 0
                  ? `Auto-type this snippet after ${settings.typerDelaySecs}s countdown`
                  : 'Auto-type this snippet into your editor'}
              >
                {typerStatus.state === 'countdown'
                  ? `${typerStatus.remainingSecs ?? 0}s`
                  : typerStatus.state === 'typing'
                    ? 'Typing'
                    : 'Type'}
              </button>
              {#if settings.typerTapEnabled}
                <label
                  class="inline-flex h-6 items-center gap-1 rounded-chip px-1.5 text-[11px] border cursor-pointer select-none transition-colors {typerStatus.state === 'tap' && tapSnippetKey === activeSnippet.key
                    ? 'bg-caution/15 border-caution/40 text-caution'
                    : 'bg-surface-container border-outline-variant text-on-surface-variant hover:text-on-surface'}"
                  title="Tap-to-Type: tick to output this snippet 1 char per keystroke (Esc stops)"
                >
                  <input
                    type="checkbox"
                    checked={typerStatus.state === 'tap' && tapSnippetKey === activeSnippet.key}
                    disabled={typerStatus.state === 'countdown' || typerStatus.state === 'typing' || typerStatus.state === 'paused'}
                    onchange={(e) => {
                      if (e.currentTarget.checked) {
                        tapSnippetKey = activeSnippet.key;
                        onStartTapType?.(activeSnippet.code);
                      } else {
                        tapSnippetKey = null;
                        onStopAutoType?.();
                      }
                    }}
                    class="w-3 h-3 accent-caution cursor-pointer"
                  />
                  <span>Tap</span>
                </label>
              {/if}
            </div>
          </div>

          {#if allCodeSnippets.length > 1}
            <div class="px-2 py-1.5 border-b border-outline-variant flex items-center gap-1 overflow-x-auto hud-scroll shrink-0">
              {#each allCodeSnippets as snip (snip.key)}
                <button
                  type="button"
                  onclick={() => (selectedSnippetIndex = snip.index)}
                  class="inline-flex h-6 items-center rounded-chip border px-1.5 font-code text-mono-xs shrink-0 cursor-pointer {activeSnippet.index === snip.index
                    ? 'border-outline-variant bg-surface-container-high text-on-surface'
                    : 'border-transparent text-on-surface-variant hover:text-on-surface'}"
                >
                  #{snip.index + 1} · {snip.language}
                </button>
              {/each}
            </div>
          {/if}

          <div class="flex-1 overflow-auto hud-scroll p-3 select-text">
            <div class="font-code text-mono-xs uppercase text-on-surface-variant mb-2">
              {activeSnippet.language} · comment-free ready
            </div>
            <pre class="font-code text-[12px] leading-[18px] text-on-surface whitespace-pre overflow-x-auto"><code>{activeSnippet.code}</code></pre>
          </div>
        </aside>
      {/if}
    </div>

    <!-- Composer: voice toggle, follow-up input, send -->
    <div class="px-3 pt-2 pb-1.5 border-t border-outline-variant shrink-0 space-y-1.5">
      <div class="flex items-center gap-1.5 rounded-window border border-outline-variant bg-surface-container-low p-1.5 focus-within:border-outline transition-colors duration-[120ms] ease-state">
        <button
          type="button"
          aria-disabled={Boolean(!listening && voiceBlockedReason)}
          aria-pressed={listening}
          onclick={() => onToggleMic?.()}
          class="inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-ctl border transition-colors duration-[120ms] ease-state {listening
            ? 'border-secondary/40 bg-secondary-container/50 text-secondary cursor-pointer'
            : voiceBlockedReason
              ? 'opacity-70 border-error/30 bg-error-container text-error cursor-not-allowed'
              : 'border-transparent text-on-surface-variant hover:bg-surface-container-high hover:text-on-surface cursor-pointer'}"
          title={!listening && voiceBlockedReason
            ? voiceBlockedReason
            : listening
              ? 'Stop voice listening (Alt+R)'
              : 'Voice input into chat (Alt+R)'}
        >
          {#if listening}
            <Mic class="w-3.5 h-3.5 led-pulse" />
          {:else}
            <MicOff class="w-3.5 h-3.5" />
          {/if}
        </button>

        <input
          bind:this={followUpInput}
          type="text"
          bind:value={followUp}
          onkeydown={handleKeyDown}
          onfocus={() => onInputFocusChange(true)}
          onblur={() => onInputFocusChange(false)}
          placeholder={aiBlockedReason
            ? 'AI API key not set. Configure in Settings...'
            : listening
              ? 'Listening... speak or type follow-up in this session...'
              : 'Ask follow-up in same session (text or mic)...'}
          class="flex-1 min-w-0 bg-transparent px-1 text-body-sm text-on-surface placeholder:text-on-surface-variant/70 outline-none select-text"
        />

        <kbd
          class="hidden @min-[600px]:inline-flex shrink-0 items-center rounded-chip border border-outline-variant bg-surface-container px-1.5 py-0.5 font-code text-mono-xs text-on-surface-variant"
          aria-hidden="true">↵</kbd>

        <button
          type="button"
          aria-disabled={Boolean(aiBlockedReason)}
          disabled={!followUp.trim()}
          onclick={submitFollowUp}
          class="inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-full transition-colors duration-[120ms] ease-state disabled:opacity-30 {aiBlockedReason
            ? 'border border-error/30 bg-error-container text-error opacity-70 cursor-not-allowed'
            : 'bg-on-surface text-on-primary hover:bg-primary cursor-pointer'}"
          title={aiBlockedReason ?? 'Send follow-up'}
        >
          <ArrowUp class="w-4 h-4" />
        </button>
      </div>

      <div class="flex items-center px-1.5 font-code text-mono-xs text-on-surface-variant">
        <span><span class="uppercase">Mode:</span> <span class="text-on-surface">{settings.activeSkill}</span></span>
      </div>
    </div>
  </div>
</div>
