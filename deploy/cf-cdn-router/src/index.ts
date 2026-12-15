const DYNAMIC_CATALOG_RE = /^catalog(?:_[^/]+)?\.(?:json(?:\.br)?|hash)$/i;

export function isDynamicCatalogPath(pathname: string): boolean {
  const trimmed = pathname.replace(/\/+$/, "");
  const last = trimmed.slice(trimmed.lastIndexOf("/") + 1);
  return DYNAMIC_CATALOG_RE.test(last);
}

export function isOriginOnlyPath(pathname: string): boolean {
  return (
    isDynamicCatalogPath(pathname) ||
    pathname.startsWith("/master-data/") ||
    pathname.startsWith("/photos/") ||
    pathname.startsWith("/production/photos/")
  );
}

export function isOriginFirstPath(pathname: string): boolean {
  return pathname.toLowerCase().startsWith("/production/notations/");
}

export function shouldFallbackToOrigin(pathname: string): boolean {
  return (
    pathname.startsWith("/production/") ||
    pathname.startsWith("/static/") ||
    pathname.startsWith("/photos/") ||
    pathname.startsWith("/master-data/")
  );
}

export async function proxyToOrigin(
  request: Request,
  originBase: string,
  fetchFn: typeof fetch = fetch,
): Promise<Response> {
  const reqUrl = new URL(request.url);
  const base = originBase.trim().replace(/\/+$/, "");
  const targetUrl = `${base}${reqUrl.pathname}${reqUrl.search}`;

  const headers = new Headers();
  const range = request.headers.get("Range");
  if (range) headers.set("Range", range);
  const ifNoneMatch = request.headers.get("If-None-Match");
  if (ifNoneMatch) headers.set("If-None-Match", ifNoneMatch);
  const ifModifiedSince = request.headers.get("If-Modified-Since");
  if (ifModifiedSince) headers.set("If-Modified-Since", ifModifiedSince);
  headers.set("X-Sod-Cf-Origin", "1");
  headers.set("User-Agent", "sod-cdn/1.0");

  return fetchFn(targetUrl, {
    method: request.method,
    headers,
    redirect: "manual",
  });
}

export async function handleCdnRequest(
  request: Request,
  assetsWorker: Fetcher,
  originBase: string,
  fetchFn: typeof fetch = fetch,
): Promise<Response> {
  if (request.method !== "GET" && request.method !== "HEAD") {
    return new Response("Method Not Allowed", {
      status: 405,
      headers: { Allow: "GET, HEAD" },
    });
  }

  const url = new URL(request.url);
  if (url.pathname === "/healthz") {
    const body =
      request.method === "HEAD"
        ? null
        : JSON.stringify({
            ok: true,
            service: "sod-cdn",
            origin: originBase,
          });
    return new Response(body, {
      status: 200,
      headers: {
        "Content-Type": "application/json; charset=utf-8",
        "Cache-Control": "no-store",
      },
    });
  }

  if (isOriginOnlyPath(url.pathname)) {
    return proxyToOrigin(request, originBase, fetchFn);
  }

  if (isOriginFirstPath(url.pathname)) {
    const originResp = await proxyToOrigin(request, originBase, fetchFn);
    if (originResp.status !== 404) {
      return originResp;
    }
    if (originResp.body) {
      try {
        await originResp.body.cancel();
      } catch {
        // ignore body cancel error
      }
    }
    return assetsWorker.fetch(request);
  }

  const assetResp = await assetsWorker.fetch(request);
  if (assetResp.status !== 404) {
    return assetResp;
  }

  if (assetResp.body) {
    try {
      await assetResp.body.cancel();
    } catch {
      // ignore body cancel error
    }
  }

  if (shouldFallbackToOrigin(url.pathname)) {
    return proxyToOrigin(request, originBase, fetchFn);
  }

  return new Response("Not Found", { status: 404 });
}

export default {
  async fetch(
    request: Request,
    env: Env,
    _ctx: ExecutionContext,
  ): Promise<Response> {
    try {
      return await handleCdnRequest(
        request,
        env.ASSETS_WORKER,
        env.ORIGIN_BASE,
      );
    } catch (err) {
      console.error(
        JSON.stringify({
          level: "error",
          msg: "Unhandled error in sod-cdn router",
          url: request.url,
          method: request.method,
          error: err instanceof Error ? err.message : String(err),
        }),
      );
      return new Response("Bad Gateway", { status: 502 });
    }
  },
} satisfies ExportedHandler<Env>;
