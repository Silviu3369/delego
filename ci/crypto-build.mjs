// The check behind ci/crypto-build.sh (M10 T10.1): what one build linked as its cryptography
// library. Reads cargo's JSON messages of that build from standard input, so an older build's
// folder is never taken for this one's; says how the assembly was made, or refuses.
//
// Usage: node ci/crypto-build.mjs <Cargo.lock>  < messages

import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { gunzipSync } from "node:zlib";

const PACKAGE = "aws-lc-sys";

/** The two settings Delego makes itself (.cargo/config.toml), each with the value 0. */
const OWN_SETTINGS = ["AWS_LC_SYS_USE_SYSTEM", "AWS_LC_SYS_USE_SYSTEM_x86_64_pc_windows_msvc"];

class Refused extends Error {}

/** The version and checksum Cargo.lock names; exactly one version. */
function locked(lockFile) {
  const packages = readFileSync(lockFile, "utf8").split("[[package]]");
  const found = packages.filter((text) => text.includes(`name = "${PACKAGE}"`));
  if (found.length !== 1) throw new Refused(`${lockFile} names ${found.length} versions of ${PACKAGE}, not one`);
  const field = (name) => found[0].match(new RegExp(`^${name} = "([^"]+)"`, "m"))?.[1];
  return { version: field("version"), checksum: field("checksum") };
}

/** The files of the crate cargo downloaded that lie in `folder`, by name. The crate must be the one
 *  Cargo.lock names: cargo checks that only when it unpacks it. */
function crateFiles(crate, checksum, folder) {
  if (!existsSync(crate)) throw new Refused(`${crate} is not there to compare with; run cargo fetch`);
  const bytes = readFileSync(crate);
  const actual = createHash("sha256").update(bytes).digest("hex");
  if (actual !== checksum) throw new Refused(`${crate} has checksum ${actual}, not Cargo.lock's ${checksum}`);
  const tar = gunzipSync(bytes);
  const files = new Map();
  const text = (from, length) => tar.toString("utf8", from, from + length).split("\0")[0];
  for (let at = 0; at + 512 <= tar.length && tar[at] !== 0; ) {
    const name = text(at, 100);
    const size = parseInt(text(at + 124, 12).trim() || "0", 8);
    if (dirname(name).endsWith(folder) && size > 0) {
      files.set(basename(name), tar.subarray(at + 512, at + 512 + size));
    }
    at += 512 + Math.ceil(size / 512) * 512;
  }
  return files;
}

/** Refuses a build that linked anything but the library it compiled in its own folder. */
function checkLinked(build, version) {
  const library = `aws_lc_${version.replaceAll(".", "_")}_crypto`;
  const libraries = build.linked_libs.join(", ");
  if (libraries !== `static=${library}`) {
    throw new Refused(`${build.out_dir} linked ${libraries || "nothing"}, not static=${library}`);
  }
  const same = (a, b) => resolve(a).toLowerCase() === resolve(b).toLowerCase();
  const own = build.linked_paths.some((path) => same(path.replace(/^[a-z]+=/, ""), build.out_dir));
  if (!own || !existsSync(join(build.out_dir, `${library}.lib`))) {
    throw new Refused(`${library} is not in the build's own folder ${build.out_dir}`);
  }
}

/** Refuses a build whose own record shows another builder or a setting Delego does not make. */
function checkRecord(record, from) {
  if (!/Building with: CC\r?$/m.test(record)) throw new Refused(`${from} does not say "Building with: CC"`);
  const settings = [...record.matchAll(/Environment Variable found '([^']*)': '([^']*)'/g)];
  const other = settings.find(([, name, value]) => !OWN_SETTINGS.includes(name) || value !== "0");
  if (other) throw new Refused(`${from} was built with ${other[1]}=${other[2]}`);
  // The compiler's settings the build looked up: "NAME = None", or the value it found.
  const found = [...record.matchAll(/^([\w.-]+) = Some\(/gm)].map(([, name]) => name);
  const flag = found.find((name) => name !== "PATH");
  if (flag) throw new Refused(`${from} was built with ${flag} set`);
  if (settings.length === 0) {
    throw new Refused(`${from} never got AWS_LC_SYS_USE_SYSTEM=0 of .cargo/config.toml (a build started outside the repository?)`);
  }
}

/** Which way the assembly was made, by the build's own record. */
function assembly(record, outDir, objects) {
  if (!record.includes("NASM command not found or failed to execute.")) {
    return `the NASM of this computer assembled its ${objects.size} files from the package's source`;
  }
  for (const [name, bytes] of objects) {
    const built = join(outDir, name);
    if (!existsSync(built)) throw new Refused(`${built} is missing`);
    if (!readFileSync(built).equals(bytes)) throw new Refused(`${built} is not the package's own object`);
  }
  return `the package's own ${objects.size} NASM objects`;
}

function check(lockFile, messages) {
  const { version, checksum } = locked(lockFile);
  const ours = messages
    .split("\n")
    .filter((line) => line.startsWith("{"))
    .map((line) => JSON.parse(line))
    .filter((message) => message.package_id?.endsWith(`#${PACKAGE}@${version}`));
  const manifest = ours.find((message) => message.manifest_path)?.manifest_path;
  const builds = ours.filter((message) => message.reason === "build-script-executed");
  if (!manifest || builds.length === 0) throw new Refused(`no build of ${PACKAGE} ${version} in cargo's messages`);

  // <registry>/src/<index>/<crate>/Cargo.toml was unpacked from <registry>/cache/<index>/<crate>.crate.
  const unpacked = dirname(manifest);
  const index = dirname(unpacked);
  const crate = join(dirname(dirname(index)), "cache", basename(index), `${basename(unpacked)}.crate`);
  const objects = crateFiles(crate, checksum, "/builder/prebuilt-nasm");
  if (objects.size === 0) throw new Refused(`${crate} holds no NASM objects`);

  return builds.map((build) => {
    checkLinked(build, version);
    const from = join(dirname(build.out_dir), "output");
    const record = readFileSync(from, "utf8");
    checkRecord(record, from);
    return `${PACKAGE} ${version}: ${assembly(record, build.out_dir, objects)} (${dirname(build.out_dir)})`;
  });
}

try {
  for (const line of check(process.argv[2], readFileSync(0, "utf8"))) console.log(`crypto-build: ${line}`);
} catch (error) {
  if (!(error instanceof Refused)) throw error;
  console.error(`crypto-build: ${error.message}`);
  process.exit(1);
}
