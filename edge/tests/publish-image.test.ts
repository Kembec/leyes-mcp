// scripts/publish-image.sh with doubles of crane, gcloud and curl: nothing leaves the machine.
import { afterAll, expect, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmdirSync, unlinkSync, utimesSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const script = join(import.meta.dir, "../../scripts/publish-image.sh");
const token = "secret-identity-token";
const roots: string[] = [];

const doubles = {
	crane: `echo "crane $*" >> "$LOG/args"
if [ "$1" = digest ]; then echo sha256:abc; exit; fi
for a in "$@"; do case $a in *.tar) cp "$a" "$LOG/";; esac; done`,
	gcloud: `echo "gcloud $*" >> "$LOG/args"
case "$*" in
  *print-identity-token*) echo ${token} ;;
  *"value(status.url)"*) echo https://service.test ;;
  *describe*)
    echo ",,rev-old,100"
    if [ -f "$LOG/updated" ]; then echo "next,https://next.test,rev-new,"; fi ;;
  *"services update "*) : > "$LOG/updated" ;;
esac`,
	curl: `echo "curl $*" >> "$LOG/args"
cat >> "$LOG/stdin"
while [ $# -gt 1 ]; do [ "$1" = -o ] && out=$2; shift; done
case $1 in "$FAIL"*) echo '{"result":{"isError":true}}' > "$out" ;; *) echo '{"result":{}}' > "$out" ;; esac
printf 200`,
};

function setup(machine = 0x3e) {
	const root = mkdtempSync(join(tmpdir(), "publish-"));
	roots.push(root);
	mkdirSync(join(root, "bin"));
	mkdirSync(join(root, "log"));
	for (const [name, body] of Object.entries(doubles)) {
		writeFileSync(join(root, "bin", name), `#!/bin/bash\n${body}\n`);
		chmodSync(join(root, "bin", name), 0o755);
	}
	const header = Buffer.alloc(64);
	header.set([0x7f, 0x45, 0x4c, 0x46, 2, 1, 1]);
	header[18] = machine;
	writeFileSync(join(root, "program"), header);
	writeFileSync(join(root, "data"), "laws");
	return root;
}

function publish(root: string, env: Record<string, string> = {}) {
	const run = Bun.spawnSync(["bash", script, join(root, "program"), join(root, "data")], {
		env: {
			PATH: `${join(root, "bin")}:${process.env.PATH}`,
			LOG: join(root, "log"),
			FAIL: "none",
			PROJECT: "p",
			REGION: "r",
			REPOSITORY: "r-docker.pkg.dev/p/repo",
			SERVICE: "s",
			...env,
		},
	});
	const read = (name: string) => (existsSync(join(root, "log", name)) ? readFileSync(join(root, "log", name), "utf8") : "");
	const args = read("args");
	return {
		code: run.exitCode,
		output: run.stdout.toString() + run.stderr.toString(),
		args,
		stdin: read("stdin"),
		moves: args.split("\n").filter((line) => line.startsWith("gcloud run services update-traffic")),
	};
}

afterAll(() => {
	for (const root of roots) {
		for (const dir of ["bin", "log"]) {
			for (const file of readdirSync(join(root, dir))) unlinkSync(join(root, dir, file));
			rmdirSync(join(root, dir));
		}
		for (const file of readdirSync(root)) unlinkSync(join(root, file));
		rmdirSync(root);
	}
});

test("publishes, checks and moves the traffic without showing a secret", () => {
	const run = publish(setup());
	expect(run.output).toContain("image: r-docker.pkg.dev/p/repo/leyes-mcp@sha256:abc");
	expect(run.code).toBe(0);
	expect(run.output).toContain("revision: rev-new");
	expect(run.output).toContain("--to-revisions=rev-old=100 --project=p --region=r");
	expect(run.output).toMatch(/DATA_VERSION=[0-9a-f]{12}\n/);
	expect(run.moves).toHaveLength(1);
	expect(run.moves[0]).toContain("--to-revisions=rev-new=100");
	expect(run.args).toContain("--entrypoint=/leyes-mcp --entrypoint=--data --entrypoint=/leyes.data");
	for (const line of run.args.split("\n").filter((l) => l.startsWith("gcloud"))) expect(line).toContain("--project=p");
	expect(run.stdin).toContain(`Bearer ${token}`);
	expect(run.output).not.toContain(token);
	expect(run.args).not.toContain(token);
});

test("stops without a required variable", () => {
	const run = publish(setup(), { SERVICE: "" });
	expect(run.code).toBe(64);
	expect(run.output).toContain("SERVICE");
	expect(run.args).toBe("");
});

test("refuses a program that is not an x86-64 ELF", () => {
	const run = publish(setup(0xb7));
	expect(run.code).toBe(64);
	expect(run.args).toBe("");
});

test("does not move the traffic if the tag fails its check", () => {
	const run = publish(setup(), { FAIL: "https://next.test" });
	expect(run.code).toBe(1);
	expect(run.moves).toHaveLength(0);
});

test("returns the traffic if the service fails its check", () => {
	const run = publish(setup(), { FAIL: "https://service.test" });
	expect(run.code).toBe(1);
	expect(run.moves).toHaveLength(2);
	expect(run.moves[1]).toContain("--to-revisions=rev-old=100");
});

test("makes the same layers from the same files", () => {
	const root = setup();
	const layers = () => ["data.tar", "program.tar"].map((name) => readFileSync(join(root, "log", name)).toString("base64"));
	expect(publish(root).code).toBe(0);
	const first = layers();
	utimesSync(join(root, "data"), 1, 1);
	expect(publish(root).code).toBe(0);
	expect(layers()).toEqual(first);
});
