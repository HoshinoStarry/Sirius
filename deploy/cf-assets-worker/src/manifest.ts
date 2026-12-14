import type { BytePatch } from "./patch-stream.ts";
import { MANIFEST } from "./manifest.generated.ts";

export interface ChunkEntry {
  size: number;
  chunkSize: number;
  count: number;
  prefix: string;
}

export interface AssetManifest {
  dirs: string[];
  iosExact: Record<number, string[]>;
  iosPlat1: Record<number, Array<[string, number]>>;
  iosSmall: Record<string, Array<[number, number]>>;
  chunks: Record<string, ChunkEntry>;
}

export interface ManifestIndex {
  exactMap: Map<string, string>;
  plat1Map: Map<string, { sourcePath: string; offset: number }>;
  smallMap: Map<string, { sourcePath: string; patches: ReadonlyArray<BytePatch> }>;
  chunksMap: Map<string, ChunkEntry>;
  stats: {
    exactCount: number;
    plat1Count: number;
    smallCount: number;
    chunkedCount: number;
  };
}

let cachedIndex: ManifestIndex | null = null;

function splitKindRel(
  kindAndSubdir: string,
  filename: string,
): { androidPath: string; iosKey: string } {
  const slash = kindAndSubdir.indexOf("/");
  if (slash === -1) {
    return {
      androidPath: `${kindAndSubdir}/android/${filename}`,
      iosKey: `${kindAndSubdir}/${filename}`,
    };
  }
  const kind = kindAndSubdir.slice(0, slash);
  const subdir = kindAndSubdir.slice(slash + 1);
  return {
    androidPath: `${kind}/android/${subdir}/${filename}`,
    iosKey: `${kind}/${subdir}/${filename}`,
  };
}

export function buildManifestIndex(manifest: AssetManifest): ManifestIndex {
  const exactMap = new Map<string, string>();
  const plat1Map = new Map<string, { sourcePath: string; offset: number }>();
  const smallMap = new Map<
    string,
    { sourcePath: string; patches: ReadonlyArray<BytePatch> }
  >();
  const chunksMap = new Map<string, ChunkEntry>();

  for (const [dirIdxStr, files] of Object.entries(manifest.iosExact)) {
    const dir = manifest.dirs[Number(dirIdxStr)];
    if (dir === undefined) continue;
    for (const fn of files) {
      const { androidPath, iosKey } = splitKindRel(dir, fn);
      exactMap.set(iosKey, androidPath);
    }
  }

  for (const [dirIdxStr, entries] of Object.entries(manifest.iosPlat1)) {
    const dir = manifest.dirs[Number(dirIdxStr)];
    if (dir === undefined) continue;
    for (const [fn, offset] of entries) {
      const { androidPath, iosKey } = splitKindRel(dir, fn);
      plat1Map.set(iosKey, { sourcePath: androidPath, offset });
    }
  }

  for (const [iosKey, rawPatches] of Object.entries(manifest.iosSmall)) {
    const slash = iosKey.indexOf("/");
    if (slash === -1) continue;
    const kind = iosKey.slice(0, slash);
    const rel = iosKey.slice(slash + 1);
    const androidPath = `${kind}/android/${rel}`;
    const sorted: BytePatch[] = rawPatches
      .map(([off, val]): BytePatch => [off, val])
      .sort((a, b) => a[0] - b[0]);
    smallMap.set(iosKey, { sourcePath: androidPath, patches: sorted });
  }

  for (const [canonicalPath, entry] of Object.entries(manifest.chunks)) {
    chunksMap.set(canonicalPath, entry);
  }

  return {
    exactMap,
    plat1Map,
    smallMap,
    chunksMap,
    stats: {
      exactCount: exactMap.size,
      plat1Count: plat1Map.size,
      smallCount: smallMap.size,
      chunkedCount: chunksMap.size,
    },
  };
}

export function getManifestIndex(): ManifestIndex {
  if (!cachedIndex) {
    cachedIndex = buildManifestIndex(MANIFEST);
  }
  return cachedIndex;
}

export interface IosResolution {
  sourcePath: string;
  patches: ReadonlyArray<BytePatch>;
}

export function resolveIosAlias(
  index: ManifestIndex,
  kind: string,
  rel: string,
): IosResolution | null {
  const iosKey = `${kind}/${rel}`;
  const exact = index.exactMap.get(iosKey);
  if (exact !== undefined) {
    return { sourcePath: exact, patches: [] };
  }
  const plat1 = index.plat1Map.get(iosKey);
  if (plat1 !== undefined) {
    return {
      sourcePath: plat1.sourcePath,
      patches: [[plat1.offset, 0x09]],
    };
  }
  const small = index.smallMap.get(iosKey);
  if (small !== undefined) {
    return {
      sourcePath: small.sourcePath,
      patches: small.patches,
    };
  }
  return null;
}
