export type BytePatch = readonly [offset: number, value: number];

export interface ByteRange {
  start: number;
  end: number;
}

/**
 * Parses an HTTP Range header (single byte range only) against `totalSize`.
 * Returns `null` when absent, `"invalid"` when unsatisfiable/malformed, or `{ start, end }`.
 */
export function parseRangeHeader(
  header: string | null,
  totalSize: number,
): ByteRange | "invalid" | null {
  if (!header) {
    return null;
  }
  const trimmed = header.trim();
  if (!trimmed.toLowerCase().startsWith("bytes=")) {
    return "invalid";
  }
  const spec = trimmed.slice(6).trim();
  if (!spec || spec.includes(",")) {
    return "invalid";
  }
  const dash = spec.indexOf("-");
  if (dash === -1) {
    return "invalid";
  }
  const startStr = spec.slice(0, dash).trim();
  const endStr = spec.slice(dash + 1).trim();

  if (totalSize <= 0) {
    return "invalid";
  }

  let start: number;
  let end: number;

  if (startStr === "") {
    if (!/^\d+$/.test(endStr)) {
      return "invalid";
    }
    const suffix = Number(endStr);
    if (!Number.isSafeInteger(suffix) || suffix <= 0) {
      return "invalid";
    }
    start = Math.max(0, totalSize - suffix);
    end = totalSize - 1;
  } else {
    if (!/^\d+$/.test(startStr)) {
      return "invalid";
    }
    start = Number(startStr);
    if (!Number.isSafeInteger(start) || start < 0 || start >= totalSize) {
      return "invalid";
    }
    if (endStr === "") {
      end = totalSize - 1;
    } else {
      if (!/^\d+$/.test(endStr)) {
        return "invalid";
      }
      end = Number(endStr);
      if (!Number.isSafeInteger(end) || end < start) {
        return "invalid";
      }
      end = Math.min(end, totalSize - 1);
    }
  }

  if (start > end || start < 0 || end >= totalSize) {
    return "invalid";
  }
  return { start, end };
}

/**
 * Applies sorted byte patches to a slice representing global byte range `[cursor, cursor + data.byteLength)`.
 * Returns the original `data` untouched (zero-copy) if no patch falls within the range.
 */
export function applyPatchesToSlice(
  data: Uint8Array,
  cursor: number,
  patches: ReadonlyArray<BytePatch>,
  patchCursorRef: { index: number },
): Uint8Array {
  const len = data.byteLength;
  if (len === 0 || patches.length === 0) {
    return data;
  }
  const sliceEnd = cursor + len;
  while (
    patchCursorRef.index < patches.length &&
    patches[patchCursorRef.index][0] < cursor
  ) {
    patchCursorRef.index++;
  }

  let idx = patchCursorRef.index;
  if (idx >= patches.length || patches[idx][0] >= sliceEnd) {
    return data;
  }

  const copy = new Uint8Array(data);
  while (idx < patches.length && patches[idx][0] < sliceEnd) {
    const [offset, value] = patches[idx];
    copy[offset - cursor] = value;
    idx++;
  }
  patchCursorRef.index = idx;
  return copy;
}

/**
 * Creates a TransformStream that patches ascending byte offsets inline without buffering the full body.
 */
export function createBytePatchStream(
  patches: ReadonlyArray<BytePatch>,
  startOffset = 0,
): TransformStream<Uint8Array, Uint8Array> {
  let cursor = startOffset;
  const patchRef = { index: 0 };

  return new TransformStream<Uint8Array, Uint8Array>({
    transform(chunk, controller) {
      if (chunk.byteLength === 0) {
        return;
      }
      const patched = applyPatchesToSlice(chunk, cursor, patches, patchRef);
      cursor += chunk.byteLength;
      controller.enqueue(patched);
    },
  });
}

export interface ChunkedStreamOptions {
  totalSize: number;
  chunkSize: number;
  rangeStart: number;
  rangeEnd: number;
  patches: ReadonlyArray<BytePatch>;
  fetchChunk: (index: number) => Promise<Response>;
}

/**
 * Streams a range `[rangeStart, rangeEnd]` from sequential chunk responses and applies patches inline.
 */
export function createChunkedStream(
  opts: ChunkedStreamOptions,
): ReadableStream<Uint8Array> {
  const { totalSize, chunkSize, rangeStart, rangeEnd, patches, fetchChunk } = opts;
  const firstChunk = Math.floor(rangeStart / chunkSize);
  const lastChunk = Math.floor(rangeEnd / chunkSize);

  let currentChunk = firstChunk;
  let currentReader: ReadableStreamDefaultReader<Uint8Array> | null = null;
  let chunkOffset = firstChunk * chunkSize;
  let chunkPos = 0;
  let cancelled = false;
  const patchRef = { index: 0 };

  const cleanupReader = async () => {
    if (currentReader) {
      const r = currentReader;
      currentReader = null;
      try {
        await r.cancel();
      } catch {
        // ignore cancel errors on cleanup
      }
    }
  };

  return new ReadableStream<Uint8Array>({
    async pull(controller) {
      try {
        while (!cancelled) {
          if (!currentReader) {
            if (currentChunk > lastChunk) {
              controller.close();
              return;
            }
            const resp = await fetchChunk(currentChunk);
            if (!resp.ok || !resp.body) {
              if (resp.body) {
                try {
                  await resp.body.cancel();
                } catch {
                  // ignore
                }
              }
              throw new Error(
                `Failed to fetch chunk ${currentChunk}: HTTP ${resp.status}`,
              );
            }
            chunkOffset = currentChunk * chunkSize;
            chunkPos = 0;
            currentReader = resp.body.getReader();
          }

          const { done, value } = await currentReader.read();
          if (done) {
            currentReader = null;
            currentChunk++;
            continue;
          }
          if (!value || value.byteLength === 0) {
            continue;
          }

          const globalStart = chunkOffset + chunkPos;
          const globalEnd = globalStart + value.byteLength - 1;
          chunkPos += value.byteLength;

          if (globalEnd < rangeStart || globalStart > rangeEnd) {
            continue;
          }

          const sliceStart = Math.max(0, rangeStart - globalStart);
          const sliceEndExclusive =
            Math.min(rangeEnd, globalEnd, totalSize - 1) - globalStart + 1;

          const sub =
            sliceStart === 0 && sliceEndExclusive === value.byteLength
              ? value
              : value.subarray(sliceStart, sliceEndExclusive);

          if (sub.byteLength === 0) {
            continue;
          }

          const emittedGlobalStart = globalStart + sliceStart;
          const out = applyPatchesToSlice(
            sub,
            emittedGlobalStart,
            patches,
            patchRef,
          );
          controller.enqueue(out);
          return;
        }
      } catch (err) {
        await cleanupReader();
        controller.error(err);
      }
    },
    async cancel() {
      cancelled = true;
      await cleanupReader();
    },
  });
}
