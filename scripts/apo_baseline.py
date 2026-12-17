"""Compare visible capture effects before setup and after rollback. No audio I/O."""

import argparse
import json
from pathlib import Path
import re
import subprocess
import sys


def probe(script):
    # -ForComparison only emits ASCII names of effects, modes and SHA-256 tokens.
    path = Path(__file__).with_name(script)
    result = subprocess.run(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-File", str(path), "-ForComparison"],
        capture_output=True, timeout=30, check=True,
    )
    return json.loads(result.stdout)


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def token(value):
    require(isinstance(value, str) and re.fullmatch("[0-9a-f]{64}", value),
            "缺少可比对的设备或配置摘要")
    return value


def fields(data):
    """Validate both saved and live data. Never treat two failures as a match."""
    require(isinstance(data, dict) and data.get("version") == 1, "对照文件版本未知")
    require(isinstance(data["capture"], list) and isinstance(data["config"], list),
            "对照文件缺少设备列表")
    result, roles, queries, configs = {}, {}, {}, set()
    for row in data["capture"]:
        device = token(row["device"])
        state = (row["defaultInput"], row["communicationsInput"], row["rawSupported"])
        require(all(type(v) is bool for v in state), "默认输入或 RAW 支持状态未知")
        require(roles.setdefault(device, state) == state, "设备信息在读取期间发生变化")
        query = (row["category"], row["processing"])
        seen = queries.setdefault(device, set())
        require(query not in seen, "音效查询记录重复")
        seen.add(query)
        fx = row["reportedEffects"]
        require(row["errorCode"] is None and isinstance(fx, list)
                and all(isinstance(v, str) and v for v in fx), "音效查询失败")
        result[("capture", device, "/".join(query))] = fx
    require(roles, "未发现可比对的录音设备")
    for index, name in enumerate(("默认录音输入", "默认通信输入")):
        selected = [device for device, state in roles.items() if state[index]]
        require(len(selected) == 1, f"{name}不明确")
        result[("role", "", name)] = selected[0]
    for device, (_, _, raw) in roles.items():
        modes = ["Default", "Raw"] if raw else ["Default"]
        expected = {(use, mode) for use in ("Communications", "Media") for mode in modes}
        require(queries[device] == expected, "音效观察缺失或类型未知")
        result[("capture", device, "RAW")] = raw

    # WinRT device IDs and MMDevices subkeys are distinct opaque identifiers.
    # Compare each inventory against itself. Never join them by display name.
    for row in data["config"]:
        device = token(row["interfaceName"])
        require(device not in configs and row["readable"] is True, "配置重复或不可读取")
        configs.add(device)
        for layer in ("stream", "mode", "endpoint"):
            slot = row[layer]
            count, modes = slot["visibleClassCount"], slot["listedModes"]
            require(type(count) is int and count >= 0 and isinstance(modes, list)
                    and all(isinstance(v, str) and v for v in modes), "音效配置不完整")
            result[("config", device, layer)] = (token(slot["fingerprint"]), count, modes)
    require(configs and len(configs) == len(roles), "两种查询的录音设备数量不同")
    return result


def changes(before, after):
    old, new = fields(before), fields(after)
    differences = []
    for key in sorted(old.keys() | new.keys()):
        if old.get(key) == new.get(key):
            continue
        source, device, name = key
        what = "新增" if key not in old else "缺失" if key not in new else "有变化"
        label = f"{source} {device[:8]} " if device else ""
        differences.append(f"{label}{name} {what}")
    return differences


def collect():
    return {
        "version": 1,
        "capture": probe("inspect-capture-effects.ps1"),
        "config": probe("inspect-apo-compatibility.ps1"),
    }


def stable_snapshot():
    first, second = collect(), collect()
    require(not changes(first, second), "两次观察不一致，无法建立稳定对照")
    return second


def save(path, data):
    fields(data)
    with path.open("x", encoding="utf-8") as output:
        json.dump(data, output, ensure_ascii=True, indent=2)
        output.write("\n")


def main():
    parser = argparse.ArgumentParser(description="只读比较默认录音设备与可见音效，保持麦克风关闭")
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("--save", type=Path, help="新建本地对照文件，不覆盖已有文件")
    group.add_argument("--compare", type=Path, help="将本机现状与指定对照文件比较")
    args = parser.parse_args()
    try:
        if args.save:
            data = stable_snapshot()
            save(args.save, data)
            print(f"已记录 {len(data['config'])} 个活动输入和 {len(data['capture'])} 条音效观察。")
        else:
            before = json.loads(args.compare.read_text(encoding="utf-8"))
            fields(before)
            differences = changes(before, stable_snapshot())
            if differences:
                print("可见配置发生变化，请逐项核实。")
                print(*differences, sep="\n")
                return 1
            print("默认输入、可见音效和所查配置与对照一致。仍需另测实际声音。")
        return 0
    except FileExistsError:
        print("对照文件已经存在，未覆盖。", file=sys.stderr)
    except subprocess.SubprocessError:
        print("无法完成只读查询。请检查 Windows PowerShell 权限和设备状态。", file=sys.stderr)
    except (OSError, ValueError, KeyError, TypeError) as exc:
        print(f"无法完成对照。{exc}", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main())
