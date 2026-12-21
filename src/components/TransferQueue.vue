<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from "vue";
import { useI18n } from "vue-i18n";
import { Alert, Badge, Button, IconButton, Progress, Spinner } from "@wirecore/wirelayer-vue";
import { ChevronDown, ChevronRight, RotateCw, X } from "@lucide/vue";
import { formatBytes, formatDuration, formatSpeed } from "../sftp";
import type { Transfer } from "../types";

/**
 * The queue at the foot of the file browser.
 *
 * What makes a transfer legible is not the percentage but the two times: how
 * long it has been running and how much longer it has to go. Both are worked
 * out here from the bytes that have arrived, because the backend reports
 * nothing but a running total — it has no idea how fast the line is either.
 *
 * A transfer that succeeds leaves the list at once, so what is on screen is
 * always what is still outstanding or still wrong. What went well is left as
 * the count in the header; a row saying "done" is not information anyone
 * comes back to.
 */
const props = defineProps<{
  transfers: Transfer[];
  /** Finished and gone from the list — all that is left of them. */
  completed: number;
  /** Their bytes, added up, for the same reason. */
  completedBytes: number;
  /**
   * Owned above, because the pane's height depends on it: collapsed, the queue
   * is only its header and must not hold on to the height it was dragged to.
   */
  collapsed: boolean;
  /**
   * Files found so far while folders are read for a transfer, or null when
   * nothing is being read. Until the walk is done there is nothing queued to
   * show, and this is what says that work has started anyway.
   */
  scanned: number | null;
  /**
   * Set while the connection is gone and the queue has stopped: whether a
   * reconnect is running, and why the last one failed.
   */
  interruption: { busy: boolean; error: string } | null;
}>();

const emit = defineEmits<{
  cancel: [id: string];
  retry: [id: string];
  dismiss: [id: string];
  cancelAll: [];
  /** The pointer is over the rows (true) or has left them; see `hold` above. */
  hold: [held: boolean];
  /** Reconnect and carry on with what the lost connection left behind. */
  resume: [];
  "update:collapsed": [collapsed: boolean];
}>();
const { t } = useI18n();

/**
 * Ticks only while something is running: the elapsed time has to move on its
 * own between progress events, and there is nothing to move once it stops.
 */
const now = ref(performance.now());
let timer: ReturnType<typeof setInterval> | undefined;

const running = computed(() => props.transfers.some((transfer) => transfer.status === "running"));

watch(
  running,
  (active) => {
    clearInterval(timer);
    timer = active ? setInterval(() => (now.value = performance.now()), 250) : undefined;
  },
  { immediate: true },
);

onBeforeUnmount(() => clearInterval(timer));

const counts = computed(() => {
  const tally = { queued: 0, running: 0, done: 0, error: 0, cancelled: 0 };
  for (const transfer of props.transfers) tally[transfer.status] += 1;
  return tally;
});

const idle = computed(() => !props.transfers.length && props.completed === 0);

// ---- Only the rows on screen ------------------------------------------------
//
// A dropped WordPress tree is ten thousand rows, each with a progress bar and
// buttons. Drawing all of them made scrolling and hovering crawl, and every
// tick of the clock above redrew the lot. Every row is the same height, so
// which ones are on screen is arithmetic: only those are drawn, inside a
// spacer as tall as the whole list.

/** Drawn above and below what is visible, so a fast scroll does not show gaps. */
const OVERSCAN = 8;

const rowsEl = ref<HTMLElement>();
const scrollTop = ref(0);
const viewport = ref(0);
/** Measured from a drawn row; the CSS sets it, this only reads it back. */
const rowHeight = ref(30);

let observer: ResizeObserver | undefined;

function measure() {
  const el = rowsEl.value;
  if (!el) return;
  scrollTop.value = el.scrollTop;
  viewport.value = el.clientHeight;
  const row = el.querySelector<HTMLElement>(".row");
  if (row?.offsetHeight) rowHeight.value = row.offsetHeight;
}

onMounted(() => {
  observer = new ResizeObserver(measure);
  watch(
    rowsEl,
    (el, old) => {
      if (old) observer?.unobserve(old);
      if (el) {
        observer?.observe(el);
        void nextTick(measure);
      }
    },
    { immediate: true },
  );
});

onBeforeUnmount(() => observer?.disconnect());

const first = computed(() =>
  Math.max(0, Math.floor(scrollTop.value / rowHeight.value) - OVERSCAN),
);

const visible = computed(() => {
  const count = Math.ceil(viewport.value / rowHeight.value) + OVERSCAN * 2;
  return props.transfers.slice(first.value, first.value + count);
});

/**
 * At most a few errors spelled out below the rows. A connection that drops
 * under a folder of thousands fails every one of them with the same sentence,
 * and thousands of alerts would bury the queue they are meant to explain.
 */
const SHOWN_FAILURES = 3;

const failures = computed(() => props.transfers.filter((entry) => entry.error));

/** How long a transfer has been going: frozen once it has ended. */
function elapsed(transfer: Transfer): number {
  if (transfer.elapsed !== undefined) return transfer.elapsed;
  if (transfer.startedAt === undefined) return 0;
  return now.value - transfer.startedAt;
}

/**
 * Averaged over the whole transfer rather than the last moment. A rate taken
 * between two progress events jumps around far too much to read, and the
 * average is also what the estimate below wants.
 *
 * Suppressed for the first quarter second, where the divisor is small enough
 * to produce a nonsense figure.
 */
function speed(transfer: Transfer): number {
  const millis = elapsed(transfer);
  return millis > 250 ? (transfer.transferred / millis) * 1000 : 0;
}

/**
 * How long a running transfer has gone without a byte arriving, once that is
 * long enough to mention — null otherwise.
 *
 * A connection that has gone away (a VPN switched on or off under it) does
 * not fail at once: the transfer simply stops moving until the server stops
 * answering. Without this the row looks the same as one that is fine.
 */
const STALL = 10_000;

function stalled(transfer: Transfer): number | null {
  if (transfer.status !== "running" || transfer.movedAt === undefined) return null;
  const quiet = now.value - transfer.movedAt;
  return quiet >= STALL ? quiet : null;
}

/** null where there is nothing to go on — no size, or not moving yet. */
function remaining(transfer: Transfer): number | null {
  if (transfer.status !== "running" || !transfer.size) return null;
  const rate = speed(transfer);
  if (rate <= 0) return null;
  return ((transfer.size - transfer.transferred) / rate) * 1000;
}

function percent(transfer: Transfer): number {
  if (transfer.status === "done") return 100;
  if (!transfer.size) return 0;
  return Math.min(100, (transfer.transferred / transfer.size) * 100);
}

/** The bar's text: a word for a transfer that is not moving, the percentage for one that is. */
function barText(transfer: Transfer): string {
  if (transfer.status === "running") {
    return t("TransferQueue.percent", { value: Math.round(percent(transfer)) });
  }
  return t(`TransferQueue.status.${transfer.status}`);
}
</script>

<template>
  <section class="queue" :class="{ collapsed }">
    <header class="head">
      <Button
        class="toggle"
        variant="text"
        size="xs"
        :leading-icon="collapsed ? ChevronRight : ChevronDown"
        :title="collapsed ? t('TransferQueue.expand') : t('TransferQueue.collapse')"
        @click="emit('update:collapsed', !collapsed)"
      >
        {{ t("TransferQueue.title") }}
      </Button>

      <span class="tally">
        <Badge v-if="counts.running" variant="info">{{
          t("TransferQueue.running", { n: counts.running })
        }}</Badge>
        <Badge v-if="counts.queued">{{ t("TransferQueue.queued", { n: counts.queued }) }}</Badge>
        <!-- The only trace successful transfers leave, since their rows go. -->
        <Badge v-if="completed" variant="success">
          {{ t("TransferQueue.completed", { n: completed, size: formatBytes(completedBytes) }) }}
        </Badge>
        <Badge v-if="counts.error" variant="danger">{{
          t("TransferQueue.failed", { n: counts.error })
        }}</Badge>
        <Badge v-if="counts.cancelled" variant="outline">{{
          t("TransferQueue.cancelled", { n: counts.cancelled })
        }}</Badge>
        <span v-if="idle" class="muted">{{ t("TransferQueue.none") }}</span>
      </span>

      <span class="spacer"></span>
      <Button
        variant="text"
        size="xs"
        :disabled="!counts.running && !counts.queued && scanned === null"
        @click="emit('cancelAll')"
      >
        {{ t("TransferQueue.cancelAll") }}
      </Button>
    </header>

    <Alert v-if="interruption" class="interrupted" status="warn" variant="simple" size="sm">
      {{ t("TransferQueue.interrupted") }}
      <template v-if="interruption.error"><br />{{ interruption.error }}</template>
      <template #actions>
        <Button variant="outline" size="sm" :disabled="interruption.busy" @click="emit('resume')">
          {{ t("TransferQueue.resume") }}
        </Button>
      </template>
    </Alert>

    <p v-if="!collapsed && scanned !== null" class="scanning">
      <Spinner size="sm" />
      {{ t("TransferQueue.scanning", { n: scanned }, scanned) }}
    </p>

    <div
      v-if="!collapsed"
      ref="rowsEl"
      class="rows"
      @scroll="measure"
      @pointerenter="emit('hold', true)"
      @pointerleave="emit('hold', false)"
    >
      <div class="spacer-rows" :style="{ height: `${transfers.length * rowHeight}px` }">
        <div class="window" :style="{ transform: `translateY(${first * rowHeight}px)` }">
          <div v-for="transfer in visible" :key="transfer.id" class="row">
            <span
              class="dir"
              :title="transfer.direction === 'download' ? t('TransferQueue.download') : t('TransferQueue.upload')"
            >
              {{ transfer.direction === "download" ? "↓" : "↑" }}
            </span>

            <span class="name" :title="`${transfer.local}\n${transfer.remote}`">
              {{ transfer.name }}
            </span>

            <!--
              The bar is the state for a running transfer and the outcome for one
              that stopped, so it stays on screen either way rather than being
              swapped for a word.
            -->
            <Progress
              :value="percent(transfer)"
              :label="transfer.name"
              size="xs"
              hide-label
              :show-value="false"
              :status="transfer.status === 'error' ? 'danger' : transfer.status === 'cancelled' ? 'neutral' : undefined"
              :bar-text="barText(transfer)"
            />

            <span class="figure">
              {{ formatBytes(transfer.transferred, true) }}
              <span v-if="transfer.size" class="muted">/ {{ formatBytes(transfer.size, true) }}</span>
            </span>

            <span
              v-if="stalled(transfer) !== null"
              class="figure stalled"
              :title="t('TransferQueue.stalledTitle')"
            >
              {{ t("TransferQueue.stalled", { time: formatDuration(stalled(transfer) ?? 0) }) }}
            </span>
            <span v-else class="figure muted">{{
              transfer.status === "running" ? formatSpeed(speed(transfer)) : ""
            }}</span>

            <!-- Elapsed and estimated side by side: the second only means
                 something next to the first. -->
            <span class="figure muted">
              {{ transfer.startedAt === undefined ? "–" : formatDuration(elapsed(transfer)) }}
              <template v-if="remaining(transfer) !== null">
                / ~{{ formatDuration(remaining(transfer) ?? 0) }}
              </template>
            </span>

            <span class="actions">
              <template v-if="transfer.status === 'running' || transfer.status === 'queued'">
                <IconButton
                  :icon="X"
                  :label="t('common.cancel')"
                  :title="t('common.cancel')"
                  variant="text"
                  size="xs"
                  @click="emit('cancel', transfer.id)"
                />
              </template>
              <!--
                Two verbs, because these are the rows that stay: one carries on
                from where the transfer stopped, the other gives it up — and says
                so, since what it throws away is what "try again" would
                have continued from.
              -->
              <!-- A finished row only lingers while the pointer holds the list
                   still; there is nothing left to do with it. -->
              <template v-else-if="transfer.status !== 'done'">
                <IconButton
                  :icon="RotateCw"
                  :label="t('TransferQueue.retry')"
                  :title="t('TransferQueue.retryTitle')"
                  variant="text"
                  size="xs"
                  @click="emit('retry', transfer.id)"
                />
                <IconButton
                  :icon="X"
                  :label="t('TransferQueue.dismiss')"
                  :title="t('TransferQueue.dismissTitle')"
                  variant="text"
                  size="xs"
                  @click="emit('dismiss', transfer.id)"
                />
              </template>
            </span>
          </div>
        </div>
      </div>

      <p v-if="!transfers.length && scanned === null" class="empty">
        {{ t("TransferQueue.empty") }}
      </p>
    </div>

    <!-- Out of the rows and onto its own line: an error message is a sentence,
         and a sentence does not fit in a table cell. -->
    <Alert
      v-for="failed in failures.slice(0, SHOWN_FAILURES)"
      :key="`e-${failed.id}`"
      class="failure"
      status="danger"
      variant="simple"
      size="sm"
    >
      <strong>{{ failed.name }}:</strong> {{ failed.error }}
    </Alert>
    <p v-if="failures.length > SHOWN_FAILURES" class="more-failures">
      {{ t("TransferQueue.moreFailures", { n: failures.length - SHOWN_FAILURES }) }}
    </p>
  </section>
</template>

<style scoped>
.queue {
  display: flex;
  flex-direction: column;
  min-height: 0;
  background: var(--color-bg-2);
  border: 1px solid var(--color-line);
  border-radius: 8px;
  overflow: hidden;
}

.head {
  display: flex;
  align-items: center;
  gap: 0.6rem;
  padding: 0.3rem 0.5rem;
  border-bottom: 1px solid var(--color-line);
}

.queue.collapsed .head {
  border-bottom: none;
}

.toggle {
  flex: 0 0 auto;
  text-transform: uppercase;
  letter-spacing: 0.04em;
}

.tally {
  display: flex;
  align-items: center;
  gap: 0.35rem;
  font-size: 0.8rem;
  color: var(--color-muted);
  white-space: nowrap;
  overflow: hidden;
}

.spacer {
  flex: 1;
}

.rows {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
}

.spacer-rows {
  position: relative;
}

/* A fixed height, so the arithmetic above holds for every row. */
.row {
  box-sizing: border-box;
  height: 1.9rem;
  display: grid;
  grid-template-columns: 1.1rem minmax(6rem, 1fr) minmax(7rem, 1.4fr) 11rem 7.5rem 9rem 4rem;
  align-items: center;
  gap: 0.55rem;
  padding: 0.2rem 0.6rem;
  font-size: 0.85rem;
  white-space: nowrap;
}

.row:hover {
  background: var(--color-line);
}

.dir {
  text-align: center;
  color: var(--color-primary);
}

.name {
  overflow: hidden;
  text-overflow: ellipsis;
}

.figure {
  font-variant-numeric: tabular-nums;
  overflow: hidden;
  text-overflow: ellipsis;
}

.muted {
  color: var(--color-muted);
}

.stalled {
  color: var(--color-warn);
}

/* Right-aligned so the one button of a running row sits where the second of a
   stopped row does, and the column does not shuffle as rows change state. */
.actions {
  display: flex;
  justify-content: flex-end;
  gap: 0.1rem;
}

.empty {
  margin: 1.1rem 0;
  text-align: center;
  color: var(--color-muted);
  font-size: 0.85rem;
}

.failure {
  padding: 0.25rem 0.6rem;
  word-break: break-word;
}

.interrupted {
  padding: 0.35rem 0.6rem;
  border-bottom: 1px solid var(--color-line);
}

.scanning {
  display: flex;
  align-items: center;
  gap: 0.5rem;
  margin: 0;
  padding: 0.35rem 0.6rem;
  font-size: 0.85rem;
  color: var(--color-muted);
  border-bottom: 1px solid var(--color-line);
}

.more-failures {
  margin: 0;
  padding: 0.2rem 0.6rem 0.35rem;
  font-size: 0.8rem;
  color: var(--color-muted);
}
</style>
