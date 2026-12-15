import assert from "node:assert/strict";
import test from "node:test";
import {
  buildManifestIndex,
  resolveIosAlias,
  type AssetManifest,
} from "../src/manifest.ts";
import {
  createBytePatchStream,
  createChunkedStream,
  parseRangeHeader,
} from "../src/patch-stream.ts";
import { handleAssetRequest, normalizeAssetPath } from "../src/index.ts";

async function readAll(stream: ReadableStream<Uint8Array>): Promise<Uint8Array> {
  const reader = stream.getReader();
  const parts: Uint8Array[] = [];
  let total = 0;
  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    parts.push(value);
    total += value.byteLength;
  }
  const out = new Uint8Array(total);
  let off = 0;
  for (const p of parts) {
    out.set(p, off);
    off += p.byteLength;
  }
  return out;
}

test("parseRangeHeader handles valid, open, suffix, and invalid ranges", () => {
  assert.deepEqual(parseRangeHeader(null, 100), null);
  assert.deepEqual(parseRangeHeader("bytes=0-9", 100), { start: 0, end: 9 });
  assert.deepEqual(parseRangeHeader("bytes=90-", 100), { start: 90, end: 99 });
  assert.deepEqual(parseRangeHeader("bytes=50-999", 100), { start: 50, end: 99 });
  assert.deepEqual(parseRangeHeader("bytes=-10", 100), { start: 90, end: 99 });
  assert.deepEqual(parseRangeHeader("bytes=-500", 100), { start: 0, end: 99 });
  assert.equal(parseRangeHeader("bytes=100-105", 100), "invalid");
  assert.equal(parseRangeHeader("bytes=10-5", 100), "invalid");
  assert.equal(parseRangeHeader("bytes=0-1,2-3", 100), "invalid");
  assert.equal(parseRangeHeader("items=0-5", 100), "invalid");
});

test("createBytePatchStream patches across chunk boundaries and non-zero startOffset", async () => {
  const input = new Uint8Array([10, 11, 12, 13, 14, 15, 16, 17, 18, 19]);
  const src = new ReadableStream<Uint8Array>({
    start(ctrl) {
      ctrl.enqueue(input.subarray(0, 3));
      ctrl.enqueue(input.subarray(3, 7));
      ctrl.enqueue(input.subarray(7, 10));
      ctrl.close();
    },
  });
  const patched = await readAll(
    src.pipeThrough(
      createBytePatchStream([
        [1, 0xaa],
        [3, 0xbb],
        [9, 0xcc],
      ]),
    ),
  );
  assert.deepEqual(
    Array.from(patched),
    [10, 0xaa, 12, 0xbb, 14, 15, 16, 17, 18, 0xcc],
  );

  // Range starting at offset 3
  const subSrc = new ReadableStream<Uint8Array>({
    start(ctrl) {
      ctrl.enqueue(input.subarray(3, 6));
      ctrl.enqueue(input.subarray(6, 10));
      ctrl.close();
    },
  });
  const subPatched = await readAll(
    subSrc.pipeThrough(
      createBytePatchStream(
        [
          [1, 0xaa],
          [3, 0xbb],
          [9, 0xcc],
        ],
        3,
      ),
    ),
  );
  assert.deepEqual(Array.from(subPatched), [0xbb, 14, 15, 16, 17, 18, 0xcc]);
});

test("createChunkedStream stitches chunks, slices ranges, and applies patches", async () => {
  const full = new Uint8Array(10);
  for (let i = 0; i < 10; i++) full[i] = i;
  const chunks = [full.subarray(0, 4), full.subarray(4, 8), full.subarray(8, 10)];

  const stream = createChunkedStream({
    totalSize: 10,
    chunkSize: 4,
    rangeStart: 2,
    rangeEnd: 8,
    patches: [
      [1, 0xff], // before range
      [3, 0x41],
      [7, 0x42],
      [9, 0xee], // after range
    ],
    fetchChunk: async (idx) => new Response(chunks[idx], { status: 200 }),
  });

  const result = await readAll(stream);
  assert.deepEqual(Array.from(result), [2, 0x41, 4, 5, 6, 0x42, 8]);
});

test("normalizeAssetPath handles production, direct, shared, traversal, and catalogs", () => {
  assert.deepEqual(
    normalizeAssetPath("/production/2d-assets/iOS/1.96.0/stamps_assets_stamp/10101.bundle"),
    {
      canonicalPath: "2d-assets/ios/stamps_assets_stamp/10101.bundle",
      kind: "2d-assets",
      platform: "ios",
      rel: "stamps_assets_stamp/10101.bundle",
    },
  );
  assert.deepEqual(
    normalizeAssetPath("/cri-assets/Android/cridata_remote_assets_criaddressables/1001.acb.bundle"),
    {
      canonicalPath: "cri-assets/android/cridata_remote_assets_criaddressables/1001.acb.bundle",
      kind: "cri-assets",
      platform: "android",
      rel: "cridata_remote_assets_criaddressables/1001.acb.bundle",
    },
  );
  assert.deepEqual(normalizeAssetPath("/production/Notations/1/expert.enc"), {
    canonicalPath: "Notations/1/expert.enc",
    kind: "Notations",
    platform: null,
    rel: "1/expert.enc",
  });
  assert.equal(normalizeAssetPath("/2d-assets/android/catalog.json"), "catalog-excluded");
  assert.equal(normalizeAssetPath("/production/cri-assets/iOS/1.96.0/catalog.hash"), "catalog-excluded");
  assert.equal(normalizeAssetPath("/2d-assets/android/../secret"), null);
});

test("handleAssetRequest resolves iOS patches, exact aliases, and chunked files", async () => {
  const androidNormal = new Uint8Array([1, 2, 0x0d, 4, 5]);
  const bigAndroid = new Uint8Array([10, 20, 30, 40, 50, 60, 70]);

  const files = new Map<string, Uint8Array>([
    ["/2d-assets/android/stamps/1.bundle", androidNormal],
    ["/cri-assets/android/cri/1001.acb.bundle", new Uint8Array([99, 98, 97])],
    ["/__chunks/abc123.000", bigAndroid.subarray(0, 4)],
    ["/__chunks/abc123.001", bigAndroid.subarray(4, 7)],
  ]);

  const manifest: AssetManifest = {
    dirs: ["2d-assets/stamps", "cri-assets/cri"],
    iosExact: { 1: ["1001.acb.bundle"] },
    iosPlat1: { 0: [["1.bundle", 2]] },
    iosSmall: { "3d-assets/anim/a.bundle": [[1, 0xaa], [5, 0xbb]] },
    chunks: {
      "3d-assets/android/anim/a.bundle": {
        size: 7,
        chunkSize: 4,
        count: 2,
        prefix: "abc123",
      },
    },
  };

  const index = buildManifestIndex(manifest);
  const mockFetcher = {
    async fetch(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
      const req = input instanceof Request ? input : new Request(input, init);
      const pathname = new URL(req.url).pathname;
      const bytes = files.get(pathname);
      if (!bytes) {
        return new Response("Not Found", { status: 404 });
      }
      const range = parseRangeHeader(req.headers.get("Range"), bytes.byteLength);
      if (range === "invalid") {
        return new Response("Range Not Satisfiable", { status: 416 });
      }
      if (range) {
        const slice = bytes.subarray(range.start, range.end + 1);
        return new Response(req.method === "HEAD" ? null : slice, {
          status: 206,
          headers: {
            "Content-Length": String(slice.byteLength),
            "Content-Range": `bytes ${range.start}-${range.end}/${bytes.byteLength}`,
          },
        });
      }
      return new Response(req.method === "HEAD" ? null : bytes, {
        status: 200,
        headers: { "Content-Length": String(bytes.byteLength) },
      });
    },
  } as Fetcher;

  // 1) 1-byte iOS patch
  const r1 = await handleAssetRequest(
    new Request("https://assets.sirius.hoshino.games/production/2d-assets/iOS/1.96.0/stamps/1.bundle"),
    mockFetcher,
    index,
  );
  assert.equal(r1.status, 200);
  assert.deepEqual(Array.from(new Uint8Array(await r1.arrayBuffer())), [1, 2, 0x09, 4, 5]);

  // 2) Exact iOS alias
  const r2 = await handleAssetRequest(
    new Request("https://assets.sirius.hoshino.games/cri-assets/ios/cri/1001.acb.bundle"),
    mockFetcher,
    index,
  );
  assert.equal(r2.status, 200);
  assert.deepEqual(Array.from(new Uint8Array(await r2.arrayBuffer())), [99, 98, 97]);

  // 3) Chunked + multi-byte patch + Range
  const r3 = await handleAssetRequest(
    new Request("https://assets.sirius.hoshino.games/3d-assets/ios/anim/a.bundle", {
      headers: { Range: "bytes=1-5" },
    }),
    mockFetcher,
    index,
  );
  assert.equal(r3.status, 206);
  assert.equal(r3.headers.get("Content-Range"), "bytes 1-5/7");
  assert.deepEqual(Array.from(new Uint8Array(await r3.arrayBuffer())), [0xaa, 30, 40, 50, 0xbb]);

  // 4) Catalog excluded
  const r4 = await handleAssetRequest(
    new Request("https://assets.sirius.hoshino.games/2d-assets/android/catalog.json"),
    mockFetcher,
    index,
  );
  assert.equal(r4.status, 404);

  // 5) Direct __chunks blocked
  const r5 = await handleAssetRequest(
    new Request("https://assets.sirius.hoshino.games/__chunks/abc123.000"),
    mockFetcher,
    index,
  );
  assert.equal(r5.status, 404);
});

test("handleAssetRequest handles public /ugc/* and authenticated /_ugc/* R2 endpoints", async () => {
  const store = new Map<string, { data: Uint8Array; contentType: string; etag: string }>();

  const makeHead = (key: string, v: { data: Uint8Array; contentType: string; etag: string }) =>
    ({
      key,
      size: v.data.byteLength,
      etag: v.etag,
      httpEtag: `"${v.etag}"`,
      uploaded: new Date("2026-12-14T00:00:00Z"),
      httpMetadata: { contentType: v.contentType },
    }) as unknown as R2Object;

  const mockBucket = {
    async head(key: string) {
      const v = store.get(key);
      return v ? makeHead(key, v) : null;
    },
    async get(key: string, opts?: R2GetOptions) {
      const v = store.get(key);
      if (!v) return null;
      let slice = v.data;
      if (opts?.range && typeof opts.range === "object" && "offset" in opts.range) {
        const off = opts.range.offset ?? 0;
        const len = opts.range.length ?? v.data.byteLength - off;
        slice = v.data.subarray(off, off + len);
      }
      return {
        ...makeHead(key, v),
        body: new ReadableStream<Uint8Array>({
          start(ctrl) {
            ctrl.enqueue(slice);
            ctrl.close();
          },
        }),
      } as unknown as R2ObjectBody;
    },
    async put(key: string, value: ReadableStream<Uint8Array> | ArrayBuffer | ArrayBufferView | string | null, opts?: R2PutOptions) {
      let data: Uint8Array;
      if (value instanceof ReadableStream) {
        data = await readAll(value);
      } else if (value instanceof Uint8Array) {
        data = value;
      } else if (typeof value === "string") {
        data = new TextEncoder().encode(value);
      } else {
        data = new Uint8Array(0);
      }
      const etag = `etag-${key}-${data.byteLength}`;
      const contentType =
        opts?.httpMetadata && !(opts.httpMetadata instanceof Headers) && opts.httpMetadata.contentType
          ? opts.httpMetadata.contentType
          : "application/octet-stream";
      const entry = { data, contentType, etag };
      store.set(key, entry);
      return makeHead(key, entry);
    },
    async delete(keys: string | string[]) {
      if (Array.isArray(keys)) {
        for (const k of keys) store.delete(k);
      } else {
        store.delete(keys);
      }
    },
    async list(opts?: R2ListOptions) {
      const prefix = opts?.prefix ?? "";
      const objects = Array.from(store.entries())
        .filter(([k]) => k.startsWith(prefix))
        .map(([k, v]) => makeHead(k, v));
      return { objects, truncated: false, cursor: undefined, delimitedPrefixes: [] } as unknown as R2Objects;
    },
  } as unknown as R2Bucket;

  const mockAssets = {
    async fetch() {
      return new Response("Not Found", { status: 404 });
    },
  } as unknown as Fetcher;

  const emptyIndex = buildManifestIndex({
    dirs: [],
    iosExact: {},
    iosPlat1: {},
    iosSmall: {},
    chunks: {},
  });

  const token = "super-secret-token";

  // 1) Auth rejected without or with wrong token
  const unauth = await handleAssetRequest(
    new Request("https://assets.sirius.hoshino.games/_ugc/custom_charts/20001/1.enc", {
      method: "PUT",
      body: new Uint8Array([1, 2, 3]),
    }),
    mockAssets,
    emptyIndex,
    mockBucket,
    token,
  );
  assert.equal(unauth.status, 401);

  const wrongAuth = await handleAssetRequest(
    new Request("https://assets.sirius.hoshino.games/_ugc/custom_charts/20001/1.enc", {
      method: "PUT",
      headers: { Authorization: "Bearer wrong" },
      body: new Uint8Array([1, 2, 3]),
    }),
    mockAssets,
    emptyIndex,
    mockBucket,
    token,
  );
  assert.equal(wrongAuth.status, 401);

  // 2) PUT via /_ugc
  const payload = new Uint8Array([10, 20, 30, 40, 50]);
  const putRes = await handleAssetRequest(
    new Request("https://assets.sirius.hoshino.games/_ugc/custom_charts/20001/1.enc", {
      method: "PUT",
      headers: { Authorization: `Bearer ${token}` },
      body: payload,
    }),
    mockAssets,
    emptyIndex,
    mockBucket,
    token,
  );
  assert.equal(putRes.status, 200);
  const putJson = (await putRes.json()) as { ok: boolean; size: number };
  assert.equal(putJson.ok, true);
  assert.equal(putJson.size, 5);

  // 3) Public GET & Range via /ugc/
  const pubGet = await handleAssetRequest(
    new Request("https://assets.sirius.hoshino.games/ugc/custom_charts/20001/1.enc"),
    mockAssets,
    emptyIndex,
    mockBucket,
    token,
  );
  assert.equal(pubGet.status, 200);
  assert.deepEqual(Array.from(new Uint8Array(await pubGet.arrayBuffer())), [10, 20, 30, 40, 50]);

  const pubRange = await handleAssetRequest(
    new Request("https://assets.sirius.hoshino.games/ugc/custom_charts/20001/1.enc", {
      headers: { Range: "bytes=1-3" },
    }),
    mockAssets,
    emptyIndex,
    mockBucket,
    token,
  );
  assert.equal(pubRange.status, 206);
  assert.equal(pubRange.headers.get("Content-Range"), "bytes 1-3/5");
  assert.deepEqual(Array.from(new Uint8Array(await pubRange.arrayBuffer())), [20, 30, 40]);

  // 4) LIST via /_ugc
  const listRes = await handleAssetRequest(
    new Request("https://assets.sirius.hoshino.games/_ugc?prefix=custom_charts/", {
      headers: { Authorization: `Bearer ${token}` },
    }),
    mockAssets,
    emptyIndex,
    mockBucket,
    token,
  );
  assert.equal(listRes.status, 200);
  const listJson = (await listRes.json()) as { ok: boolean; objects: Array<{ key: string }> };
  assert.equal(listJson.objects.length, 1);
  assert.equal(listJson.objects[0].key, "custom_charts/20001/1.enc");

  // 5) DELETE via /_ugc
  const delRes = await handleAssetRequest(
    new Request("https://assets.sirius.hoshino.games/_ugc/custom_charts/20001/1.enc", {
      method: "DELETE",
      headers: { Authorization: `Bearer ${token}` },
    }),
    mockAssets,
    emptyIndex,
    mockBucket,
    token,
  );
  assert.equal(delRes.status, 200);

  const afterDel = await handleAssetRequest(
    new Request("https://assets.sirius.hoshino.games/ugc/custom_charts/20001/1.enc"),
    mockAssets,
    emptyIndex,
    mockBucket,
    token,
  );
  assert.equal(afterDel.status, 404);
});
