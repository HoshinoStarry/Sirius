import type { AssetManifest } from "./manifest.ts";

// Placeholder manifest for repository typechecking and unit tests.
// Overwritten by scripts/build_staging.py before deployment.
export const MANIFEST: AssetManifest = {
  dirs: [],
  iosExact: {},
  iosPlat1: {},
  iosSmall: {},
  chunks: {},
};
