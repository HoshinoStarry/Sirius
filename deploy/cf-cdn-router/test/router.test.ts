import assert from "node:assert/strict";
import test from "node:test";
import {
  handleCdnRequest,
  isDynamicCatalogPath,
  isOriginFirstPath,
  isOriginOnlyPath,
  shouldFallbackToOrigin,
} from "../src/index.ts";

test("isDynamicCatalogPath detects catalog and versioned catalog files regardless of case", () => {
  assert.equal(isDynamicCatalogPath("/production/2d-assets/iOS/1.96.0/catalog.hash"), true);
  assert.equal(isDynamicCatalogPath("/production/cri-assets/Android/1.96.0/catalog.json.br"), true);
  assert.equal(isDynamicCatalogPath("/production/3d-assets/iOS/1.96.0/CATALOG.JSON"), true);
  assert.equal(isDynamicCatalogPath("/production/2d-assets/iOS/1.96.0/catalog_1.96.0.hash"), true);
  assert.equal(isDynamicCatalogPath("/production/cri-assets/iOS/1.96.0/catalog_1.96.0.json.br"), true);
  assert.equal(isDynamicCatalogPath("/production/3d-assets/iOS/1.96.0/CATALOG_1.96.0.JSON"), true);
  assert.equal(isDynamicCatalogPath("/production/2d-assets/iOS/1.96.0/stamps_assets_stamp/10101.bundle"), false);
});

test("isOriginOnlyPath routes versioned catalogs, master-data, and photos directly to origin", () => {
  assert.equal(isOriginOnlyPath("/production/2d-assets/iOS/1.96.0/catalog_1.96.0.hash"), true);
  assert.equal(isOriginOnlyPath("/master-data/production/2026-12-15/mastermemory_123_123.db"), true);
  assert.equal(isOriginOnlyPath("/photos/u1_p2.png"), true);
  assert.equal(isOriginOnlyPath("/production/photos/u1_p2.png"), true);
  assert.equal(isOriginOnlyPath("/production/2d-assets/iOS/1.96.0/10101.bundle"), false);
});

test("isOriginFirstPath detects Notations paths regardless of case", () => {
  assert.equal(isOriginFirstPath("/production/Notations/20001/1.enc"), true);
  assert.equal(isOriginFirstPath("/production/notations/10005/1.enc"), true);
  assert.equal(isOriginFirstPath("/production/2d-assets/iOS/1.96.0/10101.bundle"), false);
});

test("shouldFallbackToOrigin only allows production, static, photos, and master-data prefixes", () => {
  assert.equal(shouldFallbackToOrigin("/production/Notations/20001/1.enc"), true);
  assert.equal(shouldFallbackToOrigin("/static/banner.png"), true);
  assert.equal(shouldFallbackToOrigin("/photos/u1_p2.png"), true);
  assert.equal(shouldFallbackToOrigin("/master-data/production/2026-12-15/mastermemory_123_123.db"), true);
  assert.equal(shouldFallbackToOrigin("/robots.txt"), false);
  assert.equal(shouldFallbackToOrigin("/_sod/status"), false);
});

test("handleCdnRequest serves official assets from ASSETS_WORKER without calling origin", async () => {
  let assetsCalls = 0;
  let originCalls = 0;

  const mockAssets = {
    async fetch() {
      assetsCalls++;
      return new Response("official-bundle-bytes", { status: 200 });
    },
  } as unknown as Fetcher;

  const mockFetch = (async () => {
    originCalls++;
    return new Response("origin", { status: 200 });
  }) as unknown as typeof fetch;

  const res = await handleCdnRequest(
    new Request("https://cdn.sirius.hoshino.games/production/2d-assets/iOS/1.96.0/stamps_assets_stamp/10101.bundle"),
    mockAssets,
    "https://sirius.hoshino.games",
    mockFetch,
  );
  assert.equal(res.status, 200);
  assert.equal(await res.text(), "official-bundle-bytes");
  assert.equal(assetsCalls, 1);
  assert.equal(originCalls, 0);
});

test("handleCdnRequest routes dynamic catalogs, versioned catalogs, master-data, and photos directly to origin with X-Sod-Cf-Origin", async () => {
  let assetsCalls = 0;
  const seenUrls: string[] = [];
  const seenHeaders: Array<string | null> = [];

  const mockAssets = {
    async fetch() {
      assetsCalls++;
      return new Response("unexpected", { status: 200 });
    },
  } as unknown as Fetcher;

  const mockFetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    seenUrls.push(String(input));
    seenHeaders.push(new Headers(init?.headers).get("X-Sod-Cf-Origin"));
    return new Response("origin-data", { status: 200 });
  }) as unknown as typeof fetch;

  const paths = [
    "/production/2d-assets/iOS/1.96.0/catalog.hash",
    "/production/2d-assets/iOS/1.96.0/catalog_1.96.0.hash",
    "/production/cri-assets/iOS/1.96.0/catalog_1.96.0.json.br",
    "/production/3d-assets/iOS/1.96.0/catalog_1.96.0.json",
    "/master-data/production/2026-12-15/mastermemory_123_123.db",
    "/photos/u1_p2.png",
    "/production/photos/u1_p2.png",
  ];

  for (const p of paths) {
    const res = await handleCdnRequest(
      new Request(`https://cdn.sirius.hoshino.games${p}`),
      mockAssets,
      "https://sirius.hoshino.games",
      mockFetch,
    );
    assert.equal(res.status, 200);
    assert.equal(await res.text(), "origin-data");
  }
  assert.equal(assetsCalls, 0);
  assert.deepEqual(
    seenUrls,
    paths.map((p) => `https://sirius.hoshino.games${p}`),
  );
  assert.ok(seenHeaders.every((h) => h === "1"));
});

test("handleCdnRequest prioritizes origin for colliding custom notations without calling ASSETS_WORKER", async () => {
  let assetsCalls = 0;
  let originCalls = 0;

  const mockAssets = {
    async fetch() {
      assetsCalls++;
      return new Response("official-notation-1088", { status: 200 });
    },
  } as unknown as Fetcher;

  const mockFetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    originCalls++;
    assert.equal(new Headers(init?.headers).get("X-Sod-Cf-Origin"), "1");
    assert.equal(String(input), "https://sirius.hoshino.games/production/Notations/20001/1.enc");
    return new Response("custom-chart-1120", {
      status: 200,
      headers: { "X-Sod-Source": "custom-chart" },
    });
  }) as unknown as typeof fetch;

  const res = await handleCdnRequest(
    new Request("https://cdn.sirius.hoshino.games/production/Notations/20001/1.enc"),
    mockAssets,
    "https://sirius.hoshino.games",
    mockFetch,
  );
  assert.equal(res.status, 200);
  assert.equal(res.headers.get("X-Sod-Source"), "custom-chart");
  assert.equal(await res.text(), "custom-chart-1120");
  assert.equal(originCalls, 1);
  assert.equal(assetsCalls, 0);
});

test("handleCdnRequest falls back to ASSETS_WORKER when origin returns 404 for official notations", async () => {
  let assetsCalls = 0;
  let originCalls = 0;

  const mockAssets = {
    async fetch() {
      assetsCalls++;
      return new Response("official-notation-bytes", { status: 200 });
    },
  } as unknown as Fetcher;

  const mockFetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    originCalls++;
    assert.equal(new Headers(init?.headers).get("X-Sod-Cf-Origin"), "1");
    assert.equal(String(input), "https://sirius.hoshino.games/production/Notations/10005/1.enc");
    return new Response("Not Found", { status: 404 });
  }) as unknown as typeof fetch;

  const res = await handleCdnRequest(
    new Request("https://cdn.sirius.hoshino.games/production/Notations/10005/1.enc"),
    mockAssets,
    "https://sirius.hoshino.games",
    mockFetch,
  );
  assert.equal(res.status, 200);
  assert.equal(await res.text(), "official-notation-bytes");
  assert.equal(originCalls, 1);
  assert.equal(assetsCalls, 1);
});

test("handleCdnRequest falls back to origin on 404 for custom bundles and returns 404 for unknown roots", async () => {
  const mockAssets = {
    async fetch() {
      return new Response("Not Found", { status: 404 });
    },
  } as unknown as Fetcher;

  let originCalls = 0;
  const mockFetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    originCalls++;
    assert.equal(new Headers(init?.headers).get("X-Sod-Cf-Origin"), "1");
    assert.equal(String(input), "https://sirius.hoshino.games/production/2d-assets/iOS/1.96.0/jacket_assets_jacket/20001.bundle");
    return new Response("custom-bundle-bytes", { status: 200 });
  }) as unknown as typeof fetch;

  const customRes = await handleCdnRequest(
    new Request("https://cdn.sirius.hoshino.games/production/2d-assets/iOS/1.96.0/jacket_assets_jacket/20001.bundle"),
    mockAssets,
    "https://sirius.hoshino.games",
    mockFetch,
  );
  assert.equal(customRes.status, 200);
  assert.equal(await customRes.text(), "custom-bundle-bytes");
  assert.equal(originCalls, 1);

  const nonProdRes = await handleCdnRequest(
    new Request("https://cdn.sirius.hoshino.games/unknown.txt"),
    mockAssets,
    "https://sirius.hoshino.games",
    mockFetch,
  );
  assert.equal(nonProdRes.status, 404);
  assert.equal(originCalls, 1);
});
