# SameHear 本地开发流程

`main` 保留验证过的改动。每个任务用一个短分支，完成后合回。发布时给准确的提交打标签，平时改功能不用升版本号。

## 日常只需记住三步

1. **开始**　用 `git status -sb` 看当前分支和未提交改动。从 `main` 建一个分支，例如 `git switch -c fix/mic-status`。新功能用 `feat/`，修复用 `fix/`，工具和文档可以用 `chore/`。
2. **验证**　运行 `npm.cmd run check`。改了界面或交互时，用 `npm.cmd run check:all` 一次跑完代码和模拟界面检查。
3. **保存**　按功能分次提交。检查暂存区后提交，确认分支改动符合预期，再合回 `main`。

下面以修改麦克风状态为例。根据实际改动选择文件，命令在项目根目录的 PowerShell 中执行。

```powershell
git status -sb
git diff
git add -- src/policy.ts tests/guard.test.mjs
git diff --cached --check
git diff --cached
git commit -m "fix: 修正麦克风静音时的分享状态"
git diff --stat main...HEAD
git switch main
git merge --ff-only fix/mic-status
git status -sb
```

若主线也有新提交，快进合并会停下。先用 `git log --oneline --graph --all -12` 看分叉点，回到任务分支合入主线、解决冲突并重新验证。确认已经合并的任务分支用 `git branch -d fix/mic-status` 清理。

## 验证命令

首次从源码运行，先按 [开发指南](docs/开发指南.md#从源码运行) 安装开发依赖。使用 Windows x64、Node.js 24、带 rustfmt 和 Clippy 的 Rust 工具链、Python 3.11。界面检查还用到 Edge 和 Python Playwright。本机已验证 Playwright 1.60.0。

| 命令 | 用途 |
| --- | --- |
| `npm.cmd run check` | 核对版本和 Git 空白错误，运行前端及 Python 测试、格式检查、构建、Rust 工作区和音频样本测试、Clippy |
| `npm.cmd run check:ui` | 重新构建界面，用模拟设备运行 11 组无头 Edge 测试。截图写入 `target/screens/` |
| `npm.cmd run check:all` | 合并以上两项，界面只构建一次 |
| `npm.cmd run check:release` | 只读检查现有 ZIP、MSI、SHA-256 及本地同名版本标签记录。打包后使用 |

这些检查不打开真实麦克风、不向虚拟线送声、不安装驱动。真实通话的接听效果另行验证。桌面演练、升级测试和可选设备检查见 [验证说明](docs/开发指南.md#验证)。

## 发布一个版本

1. 同步 `Cargo.toml`、`Cargo.lock` 中的工作区包、`package.json`、`package-lock.json` 两处根版本、`src-tauri/tauri.conf.json`、[使用说明](docs/使用说明.txt)和[通话测试](docs/通话测试.txt)。Beta 的 MSI 排序号见 [installer.py](scripts/installer.py) 的 `numeric_version`。更新 README、功能清单和本次更新说明。
2. 运行 `npm.cmd run check:all`。在发布分支上提交确认过的内容，合回 `main`。打包前用 `git status -sb` 核对是否有遗漏。打包会覆盖同版本文件，保留已发布包时请使用新版本号或在另一份检出中构建。
3. 在项目根目录执行下列命令。第一次检查核对生成文件，打标签后再检查一次，可验证标签内记录的校验值。

```powershell
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
python -B -X utf8 scripts/portable.py
if ($LASTEXITCODE -ne 0) { throw "便携包生成失败" }
python -B -X utf8 scripts/installer.py
if ($LASTEXITCODE -ne 0) { throw "安装包生成失败" }
npm.cmd run check:release
if ($LASTEXITCODE -ne 0) { throw "发布检查失败" }
$version = (Get-Content -Raw -Encoding UTF8 package.json | ConvertFrom-Json).version
$sums = Get-Content -Encoding ASCII -Path "artifacts/SameHear-v$version-*.sha256"
git tag -a "v$version" -m "SameHear $version" -m ($sums -join "`n")
if ($LASTEXITCODE -ne 0) { throw "未创建标签，请检查版本是否已发布" }
npm.cmd run check:release
```

保留已发布标签。重新构建的 ZIP 或 MSI 可能因时间戳而具有不同的哈希。分发文件单独保存在 `artifacts/`，Git 中保存源代码、两个依赖锁文件、合成样音、截图及生成脚本。新检出里历史发布包链接需要对应的本地文件。

### 公开发布前检查

本地 Git 标签和 GitHub Release 是两个独立步骤。上传前先核对 `git remote -v`，只推送确认过的分支和标签。Release 使用标准安装包、便携 ZIP 和对应的 SHA-256 文件。合成音测试包、调试文件及 Git 备份留在本地。

Rust 错误信息有时会嵌入编译机的用户名或源码目录。在独立的源码目录中打包时，可以先在当前 PowerShell 进程里设置路径映射，再运行上面的打包命令。

```powershell
$env:CARGO_ENCODED_RUSTFLAGS = @(
  "--remap-path-prefix=$($env:USERPROFILE)=C:\build"
  "--remap-path-prefix=$((Get-Location).Path)=X:\samehear"
) -join [char]31
```

发布到 GitHub 的 Beta 11 重新映射了编译路径，仍使用原标签的源码。与本地初次构建的文件分开存放，公开包请按 [Beta 11 的 SHA-256 清单](docs/Beta11-SHA256SUMS.txt) 核验。后续版本建议先生成公开包，再用最终的校验值创建版本标签。

### 更新 GitHub 下载页

1. 用对应标签创建 Release 草稿。测试版勾选 Pre-release。给安装版和便携版分别注明适用场景、体积和系统要求，附上校验清单。
2. 写明本次改动、升级步骤、签名状态、驱动依赖和已知限制。引用截图时使用该版本的标签或提交，避免旧版本页面随主分支变化。
3. 核对上传文件的名称、大小和 SHA-256，再发布。同步更新 [首页](README.md)、[下载与校验](docs/FAQ.md)、[设备配置](docs/轻量通话安装.md)和[更新记录](docs/1.0-功能清单.md)里的版本及下载链接。
4. 用未登录的浏览器核对下载入口、图解和反馈入口。重新下载两个包并检查 SHA-256。已发布的包需要修正时，使用新版本号并保留原标签。

## 找回旧版和离线备份

- 查记录用 `git log --oneline --decorate -12` 和 `git tag -n7`。首个版本点是 `v1.0.0-beta.11`。
- 比较之后的变化用 `git diff --stat v1.0.0-beta.11..main`。只想拿到旧源码，可执行 `git archive --format=zip --output=../SameHear-beta11-source.zip v1.0.0-beta.11`，当前文件不会改变。
- 从旧版继续修复，可用 `git switch -c fix/from-beta11 v1.0.0-beta.11`。撤销一笔已合并的普通提交时，先查看 `git show`，再用 `git revert` 加对应提交号，保留历史。

离线备份包含本地分支、标签和已提交的历史。未提交的修改、依赖、安装包和个人设置需另行保留。

```powershell
New-Item -ItemType Directory -Force -Path artifacts/git | Out-Null
$backup = "artifacts/git/SameHear-$(git rev-parse --short HEAD).bundle"
git bundle create $backup HEAD --branches --tags
git bundle verify $backup
```

要恢复到独立目录，在能访问备份的地方执行 `git clone -b main <备份文件路径> <新目录>`。同一硬盘上的备份适合误操作恢复，跨设备备份请另存一份。
