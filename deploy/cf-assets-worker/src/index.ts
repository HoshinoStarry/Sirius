import {
  getManifestIndex,
  resolveIosAlias,
  type ManifestIndex,
} from "./manifest.ts";
import {
  createBytePatchStream,
  createChunkedStream,
  parseRangeHeader,
  type BytePatch,
} from "./patch-stream.ts";

export type WorkerEnv = Env & { UGC_AUTH_TOKEN?: string };

const PLATFORM_KINDS = new Set(["2d-assets", "3d-assets", "cri-assets"]);
const SHARED_KINDS = new Set(["static-assets", "notations", "scenes"]);
const SHARED_CANONICAL: Record<string, string> = {
  "static-assets": "static-assets",
  notations: "Notations",
  scenes: "scenes",
};
const EXCLUDED_CATALOG_NAMES = new Set([
  "catalog.json",
  "catalog.json.br",
  "catalog.hash",
]);

export interface NormalizedAsset {
  canonicalPath: string;
  kind: string;
  platform: string | null;
  rel: string;
}

/**
 * Normalizes incoming asset request paths to the canonical staging layout.
 * Returns `"catalog-excluded"` for dynamic catalog files, or `null` for invalid/unmatched paths.
 */
export function normalizeAssetPath(
  rawPathname: string,
): NormalizedAsset | "catalog-excluded" | null {
  let decoded: string;
  try {
    decoded = decodeURIComponent(rawPathname);
  } catch {
    return null;
  }

  if (decoded.includes("\\") || decoded.includes("\0")) {
    return null;
  }

  const rawParts = decoded.split("/");
  const parts: string[] = [];
  for (const seg of rawParts) {
    if (seg === "") continue;
    if (seg === "." || seg === "..") {
      return null;
    }
    parts.push(seg);
  }

  if (parts.length < 2) {
    return null;
  }

  // Strip optional /production prefix
  const rest = parts[0].toLowerCase() === "production" ? parts.slice(1) : parts;
  if (rest.length < 2) {
    return null;
  }

  const headLower = rest[0].toLowerCase();

  // Platformed categories: {kind}/{platform}/{rel} or /production/{kind}/{platform}/{version}/{rel}
  if (PLATFORM_KINDS.has(headLower)) {
    const isProductionUrl = parts[0].toLowerCase() === "production";
    const minLen = isProductionUrl ? 4 : 3;
    if (rest.length < minLen) {
      return null;
    }
    const platLower = rest[1].toLowerCase();
    if (platLower !== "android" && platLower !== "ios") {
      return null;
    }
    const relParts = isProductionUrl ? rest.slice(3) : rest.slice(2);
    if (relParts.length === 0) {
      return null;
    }
    const lastLower = relParts[relParts.length - 1].toLowerCase();
    if (EXCLUDED_CATALOG_NAMES.has(lastLower)) {
      return "catalog-excluded";
    }
    const rel = relParts.join("/");
    return {
      canonicalPath: `${headLower}/${platLower}/${rel}`,
      kind: headLower,
      platform: platLower,
      rel,
    };
  }

  // Shared categories: {shared}/{rel} or /production/{shared}/{rel}
  if (SHARED_KINDS.has(headLower)) {
    const relParts = rest.slice(1);
    if (relParts.length === 0) {
      return null;
    }
    const canonicalKind = SHARED_CANONICAL[headLower];
    const rel = relParts.join("/");
    return {
      canonicalPath: `${canonicalKind}/${rel}`,
      kind: canonicalKind,
      platform: null,
      rel,
    };
  }

  return null;
}

export function sanitizeUgcKey(raw: string): string | null {
  let decoded: string;
  try {
    decoded = decodeURIComponent(raw);
  } catch {
    return null;
  }
  if (decoded.includes("\\") || decoded.includes("\0")) {
    return null;
  }
  const parts: string[] = [];
  for (const seg of decoded.split("/")) {
    if (seg === "") continue;
    if (seg === "." || seg === "..") {
      return null;
    }
    parts.push(seg);
  }
  if (parts.length === 0) {
    return null;
  }
  return parts.join("/");
}

export function guessContentType(key: string): string {
  const lower = key.toLowerCase();
  if (lower.endsWith(".png")) return "image/png";
  if (lower.endsWith(".jpg") || lower.endsWith(".jpeg")) return "image/jpeg";
  if (lower.endsWith(".webp")) return "image/webp";
  if (lower.endsWith(".svg")) return "image/svg+xml";
  if (lower.endsWith(".ico")) return "image/x-icon";
  if (lower.endsWith(".mp3")) return "audio/mpeg";
  if (lower.endsWith(".wav")) return "audio/wav";
  if (lower.endsWith(".json")) return "application/json; charset=utf-8";
  if (lower.endsWith(".txt")) return "text/plain; charset=utf-8";
  return "application/octet-stream";
}

export async function verifyBearerToken(
  authHeader: string | null,
  expected: string,
): Promise<boolean> {
  if (!authHeader || !expected) {
    return false;
  }
  const m = /^Bearer\s+(.+)$/i.exec(authHeader.trim());
  if (!m) {
    return false;
  }
  const provided = m[1].trim();
  const enc = new TextEncoder();
  const [hashA, hashB] = await Promise.all([
    crypto.subtle.digest("SHA-256", enc.encode(provided)),
    crypto.subtle.digest("SHA-256", enc.encode(expected)),
  ]);
  const a = new Uint8Array(hashA);
  const b = new Uint8Array(hashB);
  if (a.length !== b.length) {
    return false;
  }
  let diff = 0;
  for (let i = 0; i < a.length; i++) {
    diff |= a[i] ^ b[i];
  }
  return diff === 0;
}

function buildAssetHeaders(
  contentLength: number | string | null,
  contentRange?: string,
  extraHeaders?: Headers,
): Headers {
  const headers = new Headers();
  if (extraHeaders) {
    for (const [k, v] of extraHeaders.entries()) {
      const kl = k.toLowerCase();
      if (
        kl === "content-type" ||
        kl === "cache-control" ||
        kl === "access-control-allow-origin" ||
        kl === "accept-ranges"
      ) {
        continue;
      }
      headers.set(k, v);
    }
  }
  headers.set("Content-Type", "application/octet-stream");
  headers.set("Cache-Control", "public, max-age=31536000, immutable");
  headers.set("Access-Control-Allow-Origin", "*");
  headers.set("Accept-Ranges", "bytes");
  if (contentLength !== null) {
    headers.set("Content-Length", String(contentLength));
  }
  if (contentRange) {
    headers.set("Content-Range", contentRange);
  }
  return headers;
}

function parseContentRangeStart(headerVal: string | null): number {
  if (!headerVal) return 0;
  const m = /^bytes\s+(\d+)-\d+\/(?:\d+|\*)$/i.exec(headerVal.trim());
  return m ? Number(m[1]) : 0;
}

function normalizeEtag(etag: string): string {
  const trimmed = etag.trim();
  if (trimmed.startsWith('"') || trimmed.startsWith('W/"')) {
    return trimmed;
  }
  return `"${trimmed}"`;
}

async function handleUgcRead(
  request: Request,
  ugcBucket: R2Bucket,
  key: string,
  cacheControl: string,
): Promise<Response> {
  const headObj = await ugcBucket.head(key);
  if (!headObj) {
    return new Response("Not Found", { status: 404 });
  }

  const etag = normalizeEtag(headObj.httpEtag || headObj.etag);
  const ifNoneMatch = request.headers.get("If-None-Match");
  if (ifNoneMatch && (ifNoneMatch.trim() === "*" || ifNoneMatch.trim() === etag)) {
    return new Response(null, {
      status: 304,
      headers: {
        ETag: etag,
        "Cache-Control": cacheControl,
        "Access-Control-Allow-Origin": "*",
      },
    });
  }

  const contentType =
    headObj.httpMetadata?.contentType || guessContentType(key);

  const rangeHeader = request.headers.get("Range");
  const parsedRange = parseRangeHeader(rangeHeader, headObj.size);
  if (parsedRange === "invalid") {
    return new Response("Range Not Satisfiable", {
      status: 416,
      headers: {
        "Content-Range": `bytes */${headObj.size}`,
        "Accept-Ranges": "bytes",
      },
    });
  }

  const headers = new Headers();
  headers.set("Content-Type", contentType);
  headers.set("Cache-Control", cacheControl);
  headers.set("Access-Control-Allow-Origin", "*");
  headers.set("Accept-Ranges", "bytes");
  headers.set("ETag", etag);

  if (request.method === "HEAD") {
    if (parsedRange) {
      const len = parsedRange.end - parsedRange.start + 1;
      headers.set("Content-Length", String(len));
      headers.set(
        "Content-Range",
        `bytes ${parsedRange.start}-${parsedRange.end}/${headObj.size}`,
      );
      return new Response(null, { status: 206, headers });
    }
    headers.set("Content-Length", String(headObj.size));
    return new Response(null, { status: 200, headers });
  }

  if (parsedRange) {
    const length = parsedRange.end - parsedRange.start + 1;
    const obj = await ugcBucket.get(key, {
      range: { offset: parsedRange.start, length },
    });
    if (!obj || !obj.body) {
      return new Response("Not Found", { status: 404 });
    }
    headers.set("Content-Length", String(length));
    headers.set(
      "Content-Range",
      `bytes ${parsedRange.start}-${parsedRange.end}/${headObj.size}`,
    );
    return new Response(obj.body, { status: 206, headers });
  }

  const obj = await ugcBucket.get(key);
  if (!obj || !obj.body) {
    return new Response("Not Found", { status: 404 });
  }
  headers.set("Content-Length", String(obj.size));
  return new Response(obj.body, { status: 200, headers });
}

async function handleUgcManage(
  request: Request,
  url: URL,
  ugcBucket: R2Bucket | undefined,
  ugcAuthToken: string | undefined,
): Promise<Response> {
  if (!ugcBucket) {
    return new Response("R2 UGC bucket not configured", { status: 503 });
  }
  const expected = (ugcAuthToken ?? "").trim();
  if (!expected) {
    return new Response("UGC auth token not configured", { status: 503 });
  }
  const authorized = await verifyBearerToken(
    request.headers.get("Authorization"),
    expected,
  );
  if (!authorized) {
    return new Response("Unauthorized", {
      status: 401,
      headers: { "WWW-Authenticate": "Bearer" },
    });
  }

  if (url.pathname === "/_ugc" || url.pathname === "/_ugc/") {
    if (request.method !== "GET") {
      return new Response("Method Not Allowed", {
        status: 405,
        headers: { Allow: "GET" },
      });
    }
    const prefix = url.searchParams.get("prefix") ?? undefined;
    const cursor = url.searchParams.get("cursor") ?? undefined;
    const listed = await ugcBucket.list({ prefix, cursor, limit: 1000 });
    return new Response(
      JSON.stringify({
        ok: true,
        objects: listed.objects.map((o) => ({
          key: o.key,
          size: o.size,
          etag: o.etag,
          uploaded: o.uploaded.toISOString(),
        })),
        truncated: listed.truncated,
        cursor: listed.truncated ? listed.cursor : null,
      }),
      {
        status: 200,
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "Cache-Control": "no-store",
        },
      },
    );
  }

  const rawKey = url.pathname.slice("/_ugc/".length);
  const key = sanitizeUgcKey(rawKey);
  if (!key) {
    return new Response("Bad Request", { status: 400 });
  }

  if (request.method === "GET" || request.method === "HEAD") {
    return handleUgcRead(request, ugcBucket, key, "no-store");
  }

  if (request.method === "PUT") {
    const contentType =
      request.headers.get("Content-Type") || guessContentType(key);
    const body = request.body ?? new Uint8Array(0);
    const putRes = await ugcBucket.put(key, body, {
      httpMetadata: { contentType },
    });
    return new Response(
      JSON.stringify({
        ok: true,
        key: putRes.key,
        size: putRes.size,
        etag: putRes.etag,
      }),
      {
        status: 200,
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "Cache-Control": "no-store",
        },
      },
    );
  }

  if (request.method === "DELETE") {
    await ugcBucket.delete(key);
    return new Response(JSON.stringify({ ok: true, key }), {
      status: 200,
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": "no-store",
      },
    });
  }

  return new Response("Method Not Allowed", {
    status: 405,
    headers: { Allow: "GET, HEAD, PUT, DELETE" },
  });
}

export async function handleAssetRequest(
  request: Request,
  assetsBinding: Fetcher,
  index: ManifestIndex,
  ugcBucket?: R2Bucket,
  ugcAuthToken?: string,
): Promise<Response> {
  const url = new URL(request.url);

  if (url.pathname === "/_ugc" || url.pathname.startsWith("/_ugc/")) {
    return handleUgcManage(request, url, ugcBucket, ugcAuthToken);
  }

  if (request.method !== "GET" && request.method !== "HEAD") {
    return new Response("Method Not Allowed", {
      status: 405,
      headers: { Allow: "GET, HEAD" },
    });
  }

  if (url.pathname === "/healthz") {
    const body =
      request.method === "HEAD"
        ? null
        : JSON.stringify({
            ok: true,
            stats: index.stats,
            ugcR2Enabled: Boolean(ugcBucket),
          });
    return new Response(body, {
      status: 200,
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": "no-store",
      },
    });
  }

  if (url.pathname.startsWith("/ugc/")) {
    if (!ugcBucket) {
      return new Response("Not Found", { status: 404 });
    }
    const key = sanitizeUgcKey(url.pathname.slice("/ugc/".length));
    if (!key) {
      return new Response("Not Found", { status: 404 });
    }
    return handleUgcRead(request, ugcBucket, key, "public, max-age=3600");
  }

  // Block direct public access to internal chunk directory
  if (
    url.pathname.startsWith("/__chunks/") ||
    url.pathname === "/__chunks" ||
    url.pathname === "/_headers"
  ) {
    return new Response("Not Found", { status: 404 });
  }

  const normalized = normalizeAssetPath(url.pathname);
  if (normalized === null || normalized === "catalog-excluded") {
    return new Response("Not Found", { status: 404 });
  }

  let targetPath = normalized.canonicalPath;
  let patches: ReadonlyArray<BytePatch> = [];

  if (normalized.platform === "ios") {
    const aliased = resolveIosAlias(index, normalized.kind, normalized.rel);
    if (aliased) {
      targetPath = aliased.sourcePath;
      patches = aliased.patches;
    }
  }

  const chunkEntry = index.chunksMap.get(targetPath);
  if (chunkEntry) {
    const rangeHeader = request.headers.get("Range");
    const parsedRange = parseRangeHeader(rangeHeader, chunkEntry.size);
    if (parsedRange === "invalid") {
      return new Response("Range Not Satisfiable", {
        status: 416,
        headers: {
          "Content-Range": `bytes */${chunkEntry.size}`,
          "Accept-Ranges": "bytes",
        },
      });
    }

    const isRange = parsedRange !== null;
    const rangeStart = parsedRange ? parsedRange.start : 0;
    const rangeEnd = parsedRange ? parsedRange.end : chunkEntry.size - 1;
    const respLen = rangeEnd - rangeStart + 1;
    const status = isRange ? 206 : 200;
    const contentRange = isRange
      ? `bytes ${rangeStart}-${rangeEnd}/${chunkEntry.size}`
      : undefined;

    const headers = buildAssetHeaders(respLen, contentRange);
    if (request.method === "HEAD") {
      return new Response(null, { status, headers });
    }

    const stream = createChunkedStream({
      totalSize: chunkEntry.size,
      chunkSize: chunkEntry.chunkSize,
      rangeStart,
      rangeEnd,
      patches,
      fetchChunk: (chunkIdx) => {
        const padded = String(chunkIdx).padStart(3, "0");
        const chunkUrl = new URL(
          `/__chunks/${chunkEntry.prefix}.${padded}`,
          url.origin,
        );
        return assetsBinding.fetch(new Request(chunkUrl.toString()));
      },
    });
    return new Response(stream, { status, headers });
  }

  // Non-chunked asset served via ASSETS binding
  const fwdHeaders = new Headers();
  const rangeHdr = request.headers.get("Range");
  if (rangeHdr) {
    fwdHeaders.set("Range", rangeHdr);
  }
  const ifNoneMatch = request.headers.get("If-None-Match");
  if (ifNoneMatch) {
    fwdHeaders.set("If-None-Match", ifNoneMatch);
  }
  const ifModifiedSince = request.headers.get("If-Modified-Since");
  if (ifModifiedSince) {
    fwdHeaders.set("If-Modified-Since", ifModifiedSince);
  }

  const assetUrl = new URL(`/${targetPath}`, url.origin);
  const assetResp = await assetsBinding.fetch(
    new Request(assetUrl.toString(), {
      method: request.method,
      headers: fwdHeaders,
    }),
  );

  if (assetResp.status !== 200 && assetResp.status !== 206) {
    return assetResp;
  }

  const outHeaders = buildAssetHeaders(
    assetResp.headers.get("Content-Length"),
    assetResp.headers.get("Content-Range") ?? undefined,
    assetResp.headers,
  );

  if (request.method === "HEAD" || patches.length === 0 || !assetResp.body) {
    return new Response(assetResp.body, {
      status: assetResp.status,
      headers: outHeaders,
    });
  }

  const startOffset =
    assetResp.status === 206
      ? parseContentRangeStart(assetResp.headers.get("Content-Range"))
      : 0;
  // Patches alter content bytes at same length, so strip stale ETag if present
  outHeaders.delete("ETag");

  const patchedBody = assetResp.body.pipeThrough(
    createBytePatchStream(patches, startOffset),
  );
  return new Response(patchedBody, {
    status: assetResp.status,
    headers: outHeaders,
  });
}

export default {
  async fetch(
    request: Request,
    env: WorkerEnv,
    _ctx: ExecutionContext,
  ): Promise<Response> {
    try {
      const index = getManifestIndex();
      return await handleAssetRequest(
        request,
        env.ASSETS,
        index,
        env.UGC_BUCKET,
        env.UGC_AUTH_TOKEN,
      );
    } catch (err) {
      console.error(
        JSON.stringify({
          level: "error",
          msg: "Unhandled error in sod-assets worker",
          url: request.url,
          method: request.method,
          error: err instanceof Error ? err.message : String(err),
        }),
      );
      return new Response("Internal Server Error", { status: 500 });
    }
  },
} satisfies ExportedHandler<WorkerEnv>;
