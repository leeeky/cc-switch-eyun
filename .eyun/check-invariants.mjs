// 确认逸云定制在同步上游后仍然生效。任何一项不满足都以非零退出，阻止编译和发布。
// 用法：node .eyun/check-invariants.mjs（在仓库根目录运行）
import { existsSync, readFileSync } from "node:fs";

const read = (path) => readFileSync(path, "utf8");
const errors = [];
const check = (ok, message) => {
  if (!ok) errors.push(message);
};

// 发布者、更新源与签名公钥
const conf = JSON.parse(read("src-tauri/tauri.conf.json"));
const pubkey = read(".eyun/updater-pubkey").trim();
const endpoint = read(".eyun/updater-endpoint").trim();
const updater = conf.plugins?.updater;
check(
  conf.bundle?.publisher === "EyunAI",
  "tauri.conf.json 的 bundle.publisher 不是 EyunAI",
);
check(
  conf.bundle?.createUpdaterArtifacts === true,
  "tauri.conf.json 的 bundle.createUpdaterArtifacts 不是 true",
);
check(
  updater?.pubkey === pubkey,
  "updater 公钥不是 .eyun/updater-pubkey 中的逸云公钥",
);
check(
  JSON.stringify(updater?.endpoints) === JSON.stringify([endpoint]),
  `updater 地址应只有 ${endpoint}，实际为 ${JSON.stringify(updater?.endpoints)}`,
);

// 版本号跟随上游：三处版本号都必须等于 .eyun/upstream-version，逸云不单独升版本
const upstreamVersion = read(".eyun/upstream-version").trim().replace(/^v/, "");
const cargoVersion = read("src-tauri/Cargo.toml").match(
  /^\[package\][^[]*?^version\s*=\s*"([^"]+)"/m,
)?.[1];
for (const [file, version] of [
  ["src-tauri/tauri.conf.json", conf.version],
  ["package.json", JSON.parse(read("package.json")).version],
  ["src-tauri/Cargo.toml", cargoVersion],
]) {
  check(
    version === upstreamVersion,
    `${file} 的版本号 ${version} 与上游 ${upstreamVersion} 不一致（版本号只跟随上游）`,
  );
}

// 逸云配置管道
check(
  existsSync("src-tauri/src/deeplink/company_bootstrap.rs"),
  "缺少 src-tauri/src/deeplink/company_bootstrap.rs",
);
check(
  read("src-tauri/src/lib.rs").includes("--eyun-bootstrap-pipe"),
  "lib.rs 不再处理 --eyun-bootstrap-pipe 参数",
);

// 只允许手动更新
const appUpdate = read("src-tauri/src/app_update.rs");
check(
  /fn enabled\(\) -> bool \{\s*false\s*\}/.test(appUpdate),
  "app_update.rs 的自动下载开关不再固定为 false",
);
check(
  /fn spawn_background_loop\([^)]*\)[\s\S]*enabled\(\)/.test(appUpdate),
  "app_update.rs 的后台循环不再受 enabled() 开关控制",
);
const updateContext = read("src/contexts/UpdateContext.tsx");
check(
  !/setTimeout\(\s*\(\)\s*=>\s*\{\s*checkUpdate\(\)/.test(updateContext),
  "UpdateContext.tsx 又在启动时自动检查更新",
);
check(
  !updateContext.includes("void startAutoDownload()"),
  "UpdateContext.tsx 又会自动触发后台下载",
);
check(
  read("src/components/settings/SettingsPage.tsx").includes(
    "autoUpdateEnabled={false}",
  ),
  "关于页又显示了自动更新开关",
);
check(
  read("src-tauri/src/commands/misc.rs").includes(
    endpoint.replace(/\/download\/latest\.json$/, ""),
  ),
  "更新失败时的兜底链接不再指向逸云发布页",
);

// 预设列表只显示官方预设与“自定义网关”：正式构建与开发模式都要打开开关
for (const mode of ["production", "development"]) {
  const envFile = `src/.env.${mode}`;
  check(
    existsSync(envFile) &&
      /^VITE_EYUN_ONLY_OFFICIAL_PRESETS=1\s*$/m.test(read(envFile)),
    `${envFile} 未设置 VITE_EYUN_ONLY_OFFICIAL_PRESETS=1`,
  );
}
check(
  read("src/components/providers/forms/ProviderPresetSelector.tsx").includes(
    "import.meta.env.VITE_EYUN_ONLY_OFFICIAL_PRESETS",
  ),
  "ProviderPresetSelector.tsx 不再读取 VITE_EYUN_ONLY_OFFICIAL_PRESETS 开关",
);

if (errors.length > 0) {
  for (const message of errors) console.error(`::error::${message}`);
  process.exit(1);
}
console.log("逸云定制检查通过。");
