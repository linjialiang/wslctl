// Refresh only during release preparation. Builds consume the committed pins.
import { readFileSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";

export const path = "catalog/wsl.json";
export const names = v => [
  `wsl.${v}.0.x64.msi`, `wsl.${v}.0.arm64.msi`, `Microsoft.WSL_${v}.0_x64_ARM64.msixbundle`,
];

export function pins(release) {
  const { tag_name: version, draft, prerelease, assets } = release;
  if (draft !== false || prerelease !== false || !/^\d+\.\d+\.\d+$/.test(version)) {
    throw new Error("Expected a Microsoft WSL stable release");
  }
  return { version, assets: names(version).map(name => {
    const found = assets.filter(item => item.name === name);
    const url = `https://github.com/microsoft/WSL/releases/download/${version}/${name}`;
    const asset = found[0];
    if (found.length !== 1 || asset.browser_download_url !== url || !Number.isSafeInteger(asset.size)
        || asset.size <= 0 || asset.size > 2 ** 31 || !/^sha256:[a-f0-9]{64}$/.test(asset.digest)) {
      throw new Error(`Invalid WSL asset ${name}`);
    }
    return { name, url, size: asset.size, sha256: asset.digest.slice(7) };
  }) };
}

export function runtime() {
  const locked = JSON.parse(readFileSync(path, "utf8"));
  return pins({ tag_name: locked.version, draft: false, prerelease: false,
    assets: locked.assets.map(a => ({ ...a, browser_download_url: a.url, digest: "sha256:" + a.sha256 })) });
}
if (import.meta.main) {
  const latest = JSON.parse(execFileSync("curl", ["-q", "-fsS", "--max-time", "30",
    "https://api.github.com/repos/microsoft/WSL/releases/latest"]));
  const next = pins(latest);
  writeFileSync(path, JSON.stringify(next, null, 2) + "\n");
  console.log("Review the three WSL pins, offline extraction compatibility and documentation before release.");
}
