import { client } from "./clients.mjs";
import { giteeHint, operations, ReleaseError, retryTransient } from "./operations.mjs";
import { metadata, readBundle, sums } from "../package/files.mjs";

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

// An acknowledged write can take time to appear in the release listing. Retry reads only.
async function readBack(remote, tag, commit, manifest, confirmed = [], published = false) {
  for (let attempt = 1; attempt <= 3; attempt++) {
    const release = await remote.find(tag);
    if (release) {
      checkRelease(release, tag, commit, manifest);
      if ((!published || !release.draft) && confirmed.every((name) => assetFor(release, name))) return release;
    }
    if (attempt < 3) await new Promise((resolve) => setTimeout(resolve, attempt * 1000));
  }
  throw new ReleaseError("Release or acknowledged attachments still missing after verification");
}

async function verifyAssets(remote, release, files) {
  const missing = new Map();
  for (const [name, bytes] of files) {
    const asset = assetFor(release, name);
    if (!asset) {
      missing.set(name, bytes);
      continue;
    }
    if (!(await remote.download(release, asset)).equals(bytes)) {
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
  let conflict;
  try {
    await remote.createTag(tag, commit);
  } catch (error) {
    // A concurrent publisher can win the create-only operation. Never force-update a ref.
    if (![409, 422].includes(error.cause?.status)) throw error;
    conflict = error;
  }
  for (let attempt = 1; attempt <= remote.tagReadbackAttempts; attempt++) {
    const winner = await remote.tagCommit(tag);
    if (winner === commit) return;
    if (winner) throw new ReleaseError("Remote tag mismatch after creation");
    if (attempt < remote.tagReadbackAttempts) {
      console.warn(`Tag ${tag} not yet visible. Retrying read (${attempt + 1}/${remote.tagReadbackAttempts}).`);
      await new Promise((resolve) => setTimeout(resolve, attempt * 1000));
    }
  }
  throw conflict ?? new ReleaseError("Remote tag mismatch after creation: tag not visible");
}

export async function publish(provider, { tag, commit }, files) {
  const remote = operations(provider);
  console.log(`Checking ${tag} for ${commit}`);
  const tagged = await remote.tagCommit(tag);
  let release = await remote.find(tag);
  if (release && await alreadyPublished(remote, release, tag, tagged, files)) {
    console.log(`Skipping ${tag}: already published at ${tagged}.`);
    if (tagged !== commit && tag.includes("-rc.")) {
      console.log(`Commit ${commit} kept the same RC in Cargo.toml. Check core.hooksPath and see docs/ci/release.md to publish a new RC.`);
    }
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
      "Choose a program using README.md and verify SHA256SUMS. / 请根据 README.md 选择程序并核对 SHA256SUMS。",
      "", "```", manifest, "```",
    ].join("\n");
    console.log(`Creating release ${tag}`);
    await remote.create({ tag_name: tag, name: `wslctl ${tag}`, target_commitish: commit,
      body, prerelease: tag.includes("-") });
    release = await readBack(remote, tag, commit, manifest);
  } else {
    checkRelease(release, tag, commit, manifest);
  }
  // Reject all conflicts before adding any missing files. SHA256SUMS is added last.
  let missing = await verifyAssets(remote, release, files);
  for (let attempt = 1; missing.size && attempt <= 3; attempt++) {
    if (await remote.tagCommit(tag) !== commit) throw new ReleaseError("Tag changed before upload");
    const confirmed = [...files.keys()].filter((name) => !missing.has(name));
    try {
      for (const [name, data] of missing) {
        console.log(`Uploading ${name} (attempt ${attempt})`);
        await remote.upload(release, name, data);
        confirmed.push(name);
      }
    } catch (error) {
      if (!await retryTransient(error.cause, attempt, "Upload")) throw error;
    }
    const refreshed = await readBack(remote, tag, commit, manifest, confirmed);
    if (refreshed.id !== release.id) throw new ReleaseError("Release identity changed during upload");
    release = refreshed;
    missing = await verifyAssets(remote, release, files);
  }
  if (await remote.tagCommit(tag) !== commit) throw new ReleaseError("Tag changed during upload");
  if (release.draft) {
    await remote.finish(release);
    const result = await readBack(remote, tag, commit, manifest, [...files.keys()], true);
    if (result.id !== release.id) throw new ReleaseError("Release identity changed during publication");
  }
  console.log(`Verified ${files.size} downloads for ${tag}`);
  return "published";
}

if (import.meta.main) {
  const platform = process.argv[2];
  let stage = "checking repository and credentials";
  try {
    const remote = client(platform);
    // Do not pass the platform token to git.
    delete process.env.GH_TOKEN;
    delete process.env.WSLCTL_GITEE_TOKEN;
    delete process.env.CNB_TOKEN;
    delete process.env.TWINE_PASSWORD;
    stage = "checking main push and checkout";
    const info = metadata(platform);
    stage = "verifying Windows bundle";
    const files = readBundle(info);
    if (platform === "gitee") {
      for (const [name, bytes] of files) {
        if (bytes.length > 100_000_000) throw new ReleaseError(`${name} exceeds the Gitee 100M limit`);
      }
    }
    stage = "publishing the tag and release";
    const result = await publish(remote, info, files);
    console.log(`${platform} ${info.tag} ${result}: ${remote.releasesUrl}/tag/${info.tag}`);
  } catch (error) {
    const detail = error instanceof ReleaseError ? error.message : "check inputs for this stage";
    console.error(`[${platform}] Release failed while ${stage}: ${detail}`);
    const hint = platform === "gitee" && giteeHint(error);
    if (hint) console.error(`[gitee] ${hint}`);
    process.exitCode = 1;
  }
}
