import { client } from "./clients.mjs";
import { metadata, readBundle, sums } from "../package/files.mjs";

// Only messages generated here are safe to print. Provider errors can contain signed URLs.
class ReleaseError extends Error {}

function checkRelease(release, tag, commit, manifest) {
  const body = release?.body?.replaceAll("\r\n", "\n");
  if (!commit || !release?.id || release.tag_name !== tag || release.prerelease !== tag.includes("-")
      || !body?.split("\n").includes(`Source: ${commit}`)
      || (manifest && !body.includes(`\n${manifest}\n`))) {
    throw new ReleaseError("Unexpected release identity, commit or checksum manifest");
  }
}

function assetFor(release, name) {
  const matches = (release.assets || []).filter((item) => item.name === name);
  if (matches.length > 1) throw new ReleaseError(`Duplicate release asset: ${name}`);
  return matches[0];
}

async function verifyAssets(remote, release, files, requireAll) {
  const missing = new Map();
  for (const [name, bytes] of files) {
    const asset = assetFor(release, name);
    if (!asset && !requireAll) {
      missing.set(name, bytes);
      continue;
    }
    if (!asset || !(await remote.download(release, asset)).equals(bytes)) {
      throw new ReleaseError(`Missing or conflicting release asset: ${name}`);
    }
  }
  return missing;
}

// A later commit can keep the same Cargo version. A previous job could also
// have stopped between the last upload and verification. Check the site's own bytes.
async function alreadyPublished(remote, release, tag, tagged, files) {
  checkRelease(release, tag, tagged);
  if (release.draft && !remote.finish) throw new ReleaseError("Unexpected draft on this host");
  if (release.draft || ![...files.keys()].every((name) => assetFor(release, name))) return false;
  const published = new Map();
  for (const name of files.keys()) {
    if (name !== "SHA256SUMS") {
      published.set(name, await remote.download(release, assetFor(release, name)));
    }
  }
  const manifest = await remote.download(release, assetFor(release, "SHA256SUMS"));
  if (manifest.toString() !== sums(published)) {
    throw new ReleaseError("Invalid published checksum manifest");
  }
  checkRelease(release, tag, tagged, manifest.toString().trimEnd());
  if (await remote.tagCommit(tag) !== tagged) throw new ReleaseError("Tag changed during verification");
  return true;
}

async function createTag(remote, tag, commit) {
  if (await remote.mainCommit() !== commit) {
    throw new ReleaseError("Remote main has moved or the repository is incorrect. Check the latest main run.");
  }
  console.log(`Creating ${tag} at ${commit}`);
  try {
    await remote.createTag(tag, commit);
  } catch (error) {
    // A concurrent publisher can win the create-only operation. Never force-update a ref.
    if (![409, 422].includes(error.status)) throw error;
  }
  if (await remote.tagCommit(tag) !== commit) throw new ReleaseError("Remote tag mismatch after creation");
}

export async function publish(remote, { tag, commit }, files) {
  console.log(`Checking ${tag} for ${commit}`);
  const tagged = await remote.tagCommit(tag);
  let release = await remote.find(tag);
  if (release && await alreadyPublished(remote, release, tag, tagged, files)) {
    console.log(`Skipping ${tag}: already published at ${tagged}.`);
    return "skipped";
  }
  if (tagged && tagged !== commit) {
    throw new ReleaseError("Remote tag mismatch. Resume the original run or choose a new version.");
  }
  if (!tagged) {
    await createTag(remote, tag, commit);
    release = await remote.find(tag);
  }
  const manifest = files.get("SHA256SUMS").toString().trimEnd();
  if (!release) {
    const body = [
      "Windows x64 · Unsigned / 未签名", `Source: ${commit}`, "",
      "Download the ZIP and verify SHA256SUMS. / 建议下载完整 ZIP 并核对 SHA256SUMS。",
      "", "```", manifest, "```",
    ].join("\n");
    console.log(`Creating release ${tag}`);
    release = await remote.create({ tag_name: tag, name: `wslctl ${tag}`, target_commitish: commit,
      body, prerelease: tag.includes("-") });
  }
  checkRelease(release, tag, commit, manifest);
  // Reject all conflicts before adding any missing files. SHA256SUMS is added last.
  let missing = await verifyAssets(remote, release, files, false);
  for (let attempt = 1; missing.size && attempt <= 3; attempt++) {
    if (await remote.tagCommit(tag) !== commit) throw new ReleaseError("Tag changed before upload");
    try {
      for (const [name, data] of missing) {
        console.log(`Uploading ${name} (attempt ${attempt})`);
        await remote.upload(release, name, data);
      }
    } catch (error) {
      if (attempt === 3 || [401, 403].includes(error.status)) throw error;
      await new Promise((resolve) => setTimeout(resolve, attempt * 2000));
    }
    release = await remote.find(tag);
    checkRelease(release, tag, commit, manifest);
    missing = await verifyAssets(remote, release, files, attempt === 3);
  }
  if (await remote.tagCommit(tag) !== commit) throw new ReleaseError("Tag changed during upload");
  if (release.draft) {
    await remote.finish(release);
    const result = await remote.find(tag);
    checkRelease(result, tag, commit, manifest);
    if (result.id !== release.id || result.draft || ![...files.keys()].every((name) => assetFor(result, name))) {
      throw new ReleaseError("Release is still a draft or missing assets");
    }
  }
  console.log(`Verified ${files.size} downloads for ${tag}`);
  return "published";
}

if (import.meta.main) {
  const platform = process.argv[2];
  let stage = "checking repository and credentials";
  try {
    const remote = client(platform);
    // Do not pass the platform token to git or unzip.
    delete process.env.GH_TOKEN;
    delete process.env.WSLCTL_GITEE_TOKEN;
    delete process.env.CNB_TOKEN;
    stage = "checking main push, checkout and Windows bundle";
    const info = metadata(platform);
    const files = readBundle(info);
    stage = "publishing the tag and release";
    const result = await publish(remote, info, files);
    console.log(`${platform} ${info.tag} ${result}: ${remote.releasesUrl}/tag/${info.tag}`);
  } catch (error) {
    const status = /HTTP \d{3}/.exec(error.message)?.[0];
    const detail = error instanceof ReleaseError ? error.message : status || "check CI variables and permissions";
    console.error(`Release failed while ${stage}: ${detail}`);
    process.exitCode = 1;
  }
}
