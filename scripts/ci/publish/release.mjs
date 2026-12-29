import { client } from "./clients.mjs";
import { metadata, readBundle } from "../package/files.mjs";

function checkRelease(release, tag, commit, prerelease, manifest) {
  if (!release?.id || release.tag_name !== tag || release.prerelease !== prerelease
      || !release.body?.includes(`Source: ${commit}`)
      || !release.body.replaceAll("\r\n", "\n").includes(manifest)) {
    throw new Error("Unexpected release identity, commit or checksum manifest");
  }
}

async function verifyAssets(remote, release, files, requireAll) {
  const missing = new Map();
  for (const [name, bytes] of files) {
    const matches = (release.assets || []).filter((item) => item.name === name);
    if (!matches.length && !requireAll) {
      missing.set(name, bytes);
      continue;
    }
    if (matches.length !== 1 || !(await remote.download(release, matches[0])).equals(bytes)) {
      throw new Error(`Missing, duplicate or conflicting release asset: ${name}`);
    }
  }
  return missing;
}

export async function publish(remote, { tag, commit }, files) {
  if (!await remote.verifyTag(tag, commit)) throw new Error("Remote tag mismatch");
  const prerelease = tag.includes("-");
  const manifest = files.get("SHA256SUMS").toString().trimEnd();
  const body = [
    "Windows x64 · Unsigned / 未签名", `Source: ${commit}`, "",
    "Download the ZIP and verify SHA256SUMS. / 建议下载完整 ZIP 并核对 SHA256SUMS。",
    "", "```", manifest, "```",
  ].join("\n");
  let release = await remote.find(tag);
  if (!release) {
    release = await remote.create({ tag_name: tag, name: `wslctl ${tag}`, target_commitish: commit, body, prerelease });
  }
  checkRelease(release, tag, commit, prerelease, manifest);
  // Reject all conflicts before adding any missing files. SHA256SUMS is added last.
  let missing = await verifyAssets(remote, release, files, false);
  for (let attempt = 1; missing.size && attempt <= 3; attempt++) {
    try {
      for (const [name, data] of missing) await remote.upload(release, name, data);
    } catch (error) {
      if (attempt === 3) throw error;
      await new Promise((resolve) => setTimeout(resolve, attempt * 2000));
    }
    release = await remote.find(tag);
    checkRelease(release, tag, commit, prerelease, manifest);
    missing = await verifyAssets(remote, release, files, attempt === 3);
  }
  if (!await remote.verifyTag(tag, commit)) throw new Error("Tag changed during upload");
  await remote.finish?.(release);
  console.log(`Verified ${files.size} downloads for ${tag}`);
}

if (import.meta.main) {
  try {
    const info = metadata(false);
    await publish(client(process.argv[2]), info, readBundle(info));
  } catch (error) {
    // Fetch and provider errors may include signed URLs or request credentials.
    const status = /HTTP \d{3}/.exec(error.message)?.[0];
    console.error(`Release failed (${status || "check the tag, permissions and asset integrity"}).`);
    process.exitCode = 1;
  }
}
