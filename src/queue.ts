export type RepeatMode = "off" | "all" | "one";

export type NextDecision =
  | { action: "play" | "repeat-one"; trackId: number }
  | { action: "stop" };

export type PrevDecision =
  | { action: "restart" }
  | { action: "play"; trackId: number }
  | { action: "noop" };

const SHUFFLE_STORAGE_KEY = "sonora_shuffle";
const REPEAT_STORAGE_KEY = "sonora_repeat";

function loadShuffle(): boolean {
  try {
    return localStorage.getItem(SHUFFLE_STORAGE_KEY) === "true";
  } catch {
    return false;
  }
}

function saveShuffle(enabled: boolean): void {
  try {
    localStorage.setItem(SHUFFLE_STORAGE_KEY, String(enabled));
  } catch {
    // Ignore storage errors
  }
}

function loadRepeat(): RepeatMode {
  try {
    const raw = localStorage.getItem(REPEAT_STORAGE_KEY);
    if (raw === "off" || raw === "all" || raw === "one") {
      return raw;
    }
    return "off";
  } catch {
    return "off";
  }
}

function saveRepeat(mode: RepeatMode): void {
  try {
    localStorage.setItem(REPEAT_STORAGE_KEY, mode);
  } catch {
    // Ignore storage errors
  }
}

export function fisherYates(ids: readonly number[]): number[] {
  const result = [...ids];
  for (let i = result.length - 1; i > 0; i -= 1) {
    const j = Math.floor(Math.random() * (i + 1));
    [result[i], result[j]] = [result[j], result[i]];
  }
  return result;
}

export function shuffleKeepingFirst(
  ids: readonly number[],
  firstId: number,
): number[] {
  const rest = ids.filter((id) => id !== firstId);
  const firstIdx = ids.indexOf(firstId);
  if (firstIdx === -1) {
    return fisherYates(ids);
  }
  return [firstId, ...fisherYates(rest)];
}

export function reshuffleAvoidingFirst(
  ids: readonly number[],
  avoidFirstId: number | null,
): number[] {
  const result = fisherYates(ids);
  if (
    result.length > 1 &&
    avoidFirstId !== null &&
    result[0] === avoidFirstId
  ) {
    const swapIdx = 1 + Math.floor(Math.random() * (result.length - 1));
    [result[0], result[swapIdx]] = [result[swapIdx], result[0]];
  }
  return result;
}

export class PlaybackQueue {
  originalQueue: number[] = [];
  playQueue: number[] = [];
  currentIndex = -1;
  shuffle: boolean;
  repeat: RepeatMode;

  constructor() {
    this.shuffle = loadShuffle();
    this.repeat = loadRepeat();
  }

  setQueue(ids: readonly number[], activeTrackId: number | null): void {
    this.originalQueue = [...ids];
    if (this.originalQueue.length === 0) {
      this.playQueue = [];
      this.currentIndex = -1;
      return;
    }

    if (this.shuffle) {
      if (activeTrackId !== null && this.originalQueue.includes(activeTrackId)) {
        this.playQueue = shuffleKeepingFirst(this.originalQueue, activeTrackId);
        this.currentIndex = 0;
      } else {
        this.playQueue = fisherYates(this.originalQueue);
        this.currentIndex = -1;
      }
    } else {
      this.playQueue = [...this.originalQueue];
      this.currentIndex =
        activeTrackId !== null ? this.playQueue.indexOf(activeTrackId) : -1;
    }
  }

  startFromContext(ids: readonly number[]): number | null {
    if (ids.length === 0) {
      this.originalQueue = [];
      this.playQueue = [];
      this.currentIndex = -1;
      return null;
    }
    this.originalQueue = [...ids];
    this.playQueue = this.shuffle ? fisherYates(ids) : [...ids];
    this.currentIndex = 0;
    return this.playQueue[0];
  }

  toggleShuffle(
    currentTrackId: number | null,
    fallbackIds: readonly number[],
  ): boolean {
    if (this.originalQueue.length === 0 && fallbackIds.length > 0) {
      this.originalQueue = [...fallbackIds];
    }

    this.shuffle = !this.shuffle;
    saveShuffle(this.shuffle);

    if (this.originalQueue.length === 0) {
      this.playQueue = [];
      this.currentIndex = -1;
      return this.shuffle;
    }

    if (this.shuffle) {
      if (currentTrackId !== null && this.originalQueue.includes(currentTrackId)) {
        this.playQueue = shuffleKeepingFirst(this.originalQueue, currentTrackId);
        this.currentIndex = 0;
      } else {
        this.playQueue = fisherYates(this.originalQueue);
        this.currentIndex = -1;
      }
    } else {
      this.playQueue = [...this.originalQueue];
      this.currentIndex =
        currentTrackId !== null ? this.playQueue.indexOf(currentTrackId) : -1;
    }

    return this.shuffle;
  }

  cycleRepeat(): RepeatMode {
    if (this.repeat === "off") {
      this.repeat = "all";
    } else if (this.repeat === "all") {
      this.repeat = "one";
    } else {
      this.repeat = "off";
    }
    saveRepeat(this.repeat);
    return this.repeat;
  }

  syncCurrentTrack(trackId: number | null): void {
    if (trackId === null) return;
    if (
      this.currentIndex >= 0 &&
      this.playQueue[this.currentIndex] === trackId
    ) {
      return;
    }
    const idx = this.playQueue.indexOf(trackId);
    if (idx !== -1) {
      this.currentIndex = idx;
    }
  }

  next(
    reason: "auto" | "manual",
    currentTrackId: number | null,
    fallbackIds: readonly number[],
  ): NextDecision {
    if (this.playQueue.length === 0 && fallbackIds.length > 0) {
      this.setQueue(fallbackIds, currentTrackId);
    }
    if (this.playQueue.length === 0) {
      return { action: "stop" };
    }

    this.syncCurrentTrack(currentTrackId);

    if (reason === "auto" && this.repeat === "one") {
      const target =
        currentTrackId ??
        (this.currentIndex >= 0
          ? this.playQueue[this.currentIndex]
          : this.playQueue[0]);
      return { action: "repeat-one", trackId: target };
    }

    if (this.currentIndex === -1) {
      this.currentIndex = 0;
      return { action: "play", trackId: this.playQueue[0] };
    }

    if (this.currentIndex + 1 < this.playQueue.length) {
      this.currentIndex += 1;
      return { action: "play", trackId: this.playQueue[this.currentIndex] };
    }

    if (this.repeat === "off") {
      return { action: "stop" };
    }

    const lastTrackId = this.playQueue[this.currentIndex] ?? currentTrackId;
    if (this.shuffle && this.originalQueue.length > 1) {
      this.playQueue = reshuffleAvoidingFirst(this.originalQueue, lastTrackId);
    }
    this.currentIndex = 0;
    return { action: "play", trackId: this.playQueue[0] };
  }

  prev(
    positionSec: number,
    currentTrackId: number | null,
    fallbackIds: readonly number[],
  ): PrevDecision {
    if (currentTrackId !== null && positionSec > 3) {
      return { action: "restart" };
    }

    if (this.playQueue.length === 0 && fallbackIds.length > 0) {
      this.setQueue(fallbackIds, currentTrackId);
    }
    if (this.playQueue.length === 0) {
      return { action: "noop" };
    }

    this.syncCurrentTrack(currentTrackId);

    if (this.currentIndex > 0) {
      this.currentIndex -= 1;
      return { action: "play", trackId: this.playQueue[this.currentIndex] };
    }

    if (this.repeat === "all" || this.repeat === "one") {
      this.currentIndex = this.playQueue.length - 1;
      return { action: "play", trackId: this.playQueue[this.currentIndex] };
    }

    if (currentTrackId !== null) {
      return { action: "restart" };
    }

    this.currentIndex = 0;
    return { action: "play", trackId: this.playQueue[0] };
  }

  removeTrack(trackId: number): void {
    this.originalQueue = this.originalQueue.filter((id) => id !== trackId);
    const idx = this.playQueue.indexOf(trackId);
    if (idx !== -1) {
      this.playQueue.splice(idx, 1);
      if (this.playQueue.length === 0) {
        this.currentIndex = -1;
      } else if (idx < this.currentIndex) {
        this.currentIndex -= 1;
      } else if (idx === this.currentIndex) {
        this.currentIndex = Math.min(
          this.currentIndex,
          this.playQueue.length - 1,
        );
      }
    }
  }

  reconcileContext(contextIds: readonly number[]): void {
    const contextSet = new Set(contextIds);
    const currentTrackId =
      this.currentIndex >= 0 ? (this.playQueue[this.currentIndex] ?? null) : null;

    const survivingOriginal = this.originalQueue.filter((id) =>
      contextSet.has(id),
    );
    const originalSet = new Set(survivingOriginal);
    const added = contextIds.filter((id) => !originalSet.has(id));
    this.originalQueue = [...survivingOriginal, ...added];

    const survivingPlay = this.playQueue.filter((id) => contextSet.has(id));
    const playSet = new Set(survivingPlay);
    const addedForPlay = contextIds.filter((id) => !playSet.has(id));
    const nextAdded = this.shuffle ? fisherYates(addedForPlay) : addedForPlay;

    this.playQueue = [...survivingPlay, ...nextAdded];

    if (this.playQueue.length === 0) {
      this.currentIndex = -1;
    } else if (currentTrackId !== null) {
      const idx = this.playQueue.indexOf(currentTrackId);
      this.currentIndex =
        idx !== -1 ? idx : Math.min(this.currentIndex, this.playQueue.length - 1);
    } else {
      this.currentIndex = -1;
    }
  }
}
