"""Build a current-user Windows x64 MSI using Python 3.11 and Windows Installer.
All payloads come from the verified portable release. No custom actions,
driver operations, application launch or external download.
"""
import ctypes as ct
import hashlib
import json
from pathlib import Path
import re
from tempfile import TemporaryDirectory
import uuid
import warnings

with warnings.catch_warnings():
    warnings.simplefilter("ignore", DeprecationWarning)
    import msilib as m
    from msilib import add_data, schema, sequence

ROOT = Path(__file__).resolve().parents[1]
VERSION = json.loads((ROOT / "package.json").read_bytes())["version"]
FAMILY = uuid.UUID("07dfb098-4c19-431c-9be8-1ef07c03db32")
FILES = {"SameHear.exe": "SameHear.exe", "使用说明.txt": "GUIDE.TXT|使用说明.txt",
         "ThirdPartyNotices.txt": "NOTICES.TXT|ThirdPartyNotices.txt",
         "WebView2Loader.dll": "WEBVIEW2.DLL|WebView2Loader.dll"}


def guid(value):
    return "{" + str(value).upper() + "}"


def product_code(family, version):
    return guid(uuid.uuid5(family, "release/" + version))


def numeric_version(version):
    # Windows Installer compares three numeric parts. Keep Beta below 1.0.0.
    beta = re.fullmatch(r"1\.0\.0-beta\.([1-9]\d{0,3})", version)
    if beta:
        return "0.99." + beta[1]
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise ValueError("Unsupported release version")
    return version


def codepage(path):
    # _ForceCodepage must be imported before localized rows. This also works
    # on Windows installations whose default system locale is not Chinese.
    dll = ct.WinDLL("msi")
    u32, wide = ct.c_uint, ct.c_wchar_p
    db = u32()
    dll.MsiOpenDatabaseW.argtypes = [wide, ct.c_void_p, ct.POINTER(u32)]
    dll.MsiDatabaseImportW.argtypes = [u32, wide, wide]
    def check(result):
        if result:
            raise ct.WinError(result)
    with TemporaryDirectory(dir=path.parent) as tmp:
        f = Path(tmp) / "locale.idt"
        f.write_bytes(b"\r\n\r\n936\t_ForceCodepage\r\n")
        check(dll.MsiOpenDatabaseW(str(path), 1, ct.byref(db)))
        try:
            check(dll.MsiDatabaseImportW(db, tmp, f.name))
            check(dll.MsiDatabaseCommit(db))
        finally:
            dll.MsiCloseHandle(db)


def dialogs(db):
    add_data(db, "TextStyle", [("Normal", "Microsoft YaHei UI", 9, None, 0),
                              ("Title", "Microsoft YaHei UI", 13, 0x404c15, 1)])
    add_data(db, "Property", [("DefaultUIFont", "Normal")])
    # Basic and silent installs still run the same guarded execute sequence.
    for name, condition, order, title, body, accept in [
        ("Welcome", "NOT Installed AND NOT REMOVE", 1100, "安装 [ProductName]",
         "请先退出旧版。本次仅为当前用户安装 SameHear 和开始菜单快捷方式，不改动音频设备。"
         "首次通话分享可在应用内按需获取官方 VB-CABLE，安装驱动需管理员确认。", "安装"),
        ("Maintenance", "Installed AND NOT REMOVE AND NOT REINSTALL", 1110, "卸载 [ProductName]？",
         "将删除程序文件和开始菜单快捷方式。个人偏好和单独安装的 VB-CABLE 会保留。", "卸载"),
        ("Finished", None, -1, "操作完成",
         "安装后可从开始菜单打开 SameHear。打开程序不会自动开麦或分享声音。", "完成"),
        ("Aborted", None, -2, "已取消操作", "可随时重新运行安装程序。", "关闭"),
        ("Failed", None, -3, "无法完成操作", "请退出 SameHear 后重试，或使用便携版。", "关闭")
    ]:
        confirm = order > 0
        d = m.Dialog(db, name, 50, 50, 332, 162, 3, "[ProductName]", "Accept", "Accept", "Cancel" if confirm else "Accept")
        d.text("Title", 16, 12, 300, 26, 3, r"{\Title}" + title)
        d.text("Detail", 16, 45, 300, 60, 3, body)
        d.line("Divider", 0, 115, 332, 1)
        ok = d.pushbutton("Accept", 246, 126, 70, 23, 3, accept, "Cancel" if confirm else "Accept")
        if name == "Maintenance":
            ok.event("[REMOVE]", "ALL", ordering=1)
        ok.event("EndDialog", "Return" if confirm else "Exit", ordering=2)
        if confirm:
            d.pushbutton("Cancel", 168, 126, 70, 23, 3, "取消", "Accept").event("EndDialog", "Exit")
        add_data(db, "InstallUISequence", [(name, condition, order)])


def add_sequences(db):
    for table in ["InstallExecuteSequence", "InstallUISequence", "AdminExecuteSequence", "AdminUISequence"]:
        rows = []
        for action, condition, order in getattr(sequence, table):
            if order <= 0:
                continue
            if action == "LaunchConditions":
                order = 300  # After FindRelatedProducts, before costing.
            if action == "RemoveExistingProducts":
                condition, order = "OLDERPRODUCT", 1510
            rows.append((action, condition, order))
        add_data(db, table, rows)
    dialogs(db)


def build(folder, path, version=VERSION, family=FAMILY, app="SameHear"):
    assert path.suffix == ".msi" and app.isalnum() and not path.exists()
    assert family != FAMILY or app == "SameHear"
    label = app + " " + version
    number = numeric_version(version)
    db = m.init_database(str(path), schema, label, product_code(family, version), number, "SameHear")
    db.Close()
    codepage(path)
    db = m.OpenDatabase(str(path), m.MSIDBOPEN_TRANSACT)
    try:
        summary = db.GetSummaryInformation(8)
        summary.SetProperty(m.PID_TEMPLATE, "x64;2052")
        summary.SetProperty(m.PID_WORDCOUNT, 10)
        summary.SetProperty(m.PID_PAGECOUNT, 500)
        summary.SetProperty(m.PID_APPNAME, "SameHear Windows Installer")
        summary.Persist()
        del summary
        view = db.OpenView("UPDATE `Property` SET `Value`='2052' WHERE `Property`='ProductLanguage'")
        view.Execute(None)
        view.Close()
        add_data(db, "Property", [
            ("UpgradeCode", guid(family)), ("ARPNOMODIFY", "1"),
            ("ARPPRODUCTICON", "AppIcon.exe"), ("INSTALLLEVEL", "1"),
            ("SecureCustomProperties", "OLDERPRODUCT;NEWERPRODUCT"),
            ("REBOOT", "ReallySuppress"), ("MSIRESTARTMANAGERCONTROL", "DisableShutdown"),
        ])
        add_data(db, "Upgrade", [
            (guid(family), "0.0.0", number, None, 256, None, "OLDERPRODUCT"),
            (guid(family), number, None, None, 2, None, "NEWERPRODUCT"),
        ])
        add_data(db, "LaunchCondition", [
            ("Installed OR (VersionNT64 AND NOT ALLUSERS)", "请使用 64 位 Windows 并仅为当前用户安装。"),
            ("Installed OR NOT NEWERPRODUCT", "已安装较新版本的 SameHear。"),
        ])
        add_data(db, "Directory", [
            ("TARGETDIR", None, "SourceDir"),
            ("LocalAppDataFolder", "TARGETDIR", "."),
            ("UserPrograms", "LocalAppDataFolder", "Programs"),
            ("INSTALLDIR", "UserPrograms", "SAMEHEAR|" + app if len(app) > 8 else app),
            ("ProgramMenuFolder", "TARGETDIR", "."),
        ])
        add_data(db, "Feature", [("Desktop", None, app, label, 1, 1, None, 0)])
        component = guid(uuid.uuid5(family, "CurrentUserApplication"))
        add_data(db, "Component", [("Application", component, "INSTALLDIR", 260, None, "AppVersion")])
        add_data(db, "FeatureComponents", [("Desktop", "Application")])
        add_data(db, "Registry", [("AppVersion", 1, "Software\\" + app + "\\Installer", "Version", version, "Application")])
        add_data(db, "RemoveFile", [("RemoveAppFolder", "Application", None, "INSTALLDIR", 2)])
        add_data(db, "Icon", [("AppIcon.exe", m.Binary(str(ROOT / "src-tauri/icons/icon.ico")))])
        add_data(db, "Shortcut", [("OpenApp", "ProgramMenuFolder", "SH|" + app if len(app) > 8 else app,
                                  "Application", "[#MainExe]", None, label, None, "AppIcon.exe", 0, 1, "INSTALLDIR")])
        cab = m.CAB("SameHear.cab")
        for index, (filename, dest) in enumerate(FILES.items()):
            source = folder / filename
            if filename == "WebView2Loader.dll" and not source.exists():
                continue
            seq, key = cab.append(str(source), filename, "MainExe" if index == 0 else "File" + str(index))
            add_data(db, "File", [(key, "Application", dest, source.stat().st_size, None, None, 512, seq)])
        add_sequences(db)
        cab.commit(db)
        db.Commit()
    finally:
        db.Close()


def main():
    folder = ROOT / "artifacts" / f"SameHear-v{VERSION}-win-x64"
    target = folder.with_name(folder.name + ".msi")
    with TemporaryDirectory(prefix="msi-", dir=ROOT / "target") as tmp:
        file = Path(tmp) / target.name
        build(folder, file)
        file.replace(target)
    digest = hashlib.sha256(target.read_bytes()).hexdigest()
    target.with_suffix(".msi.sha256").write_text(f"{digest}  {target.name}\n", encoding="ascii")
    print(target, f"SHA-256 {digest}", sep="\n")


if __name__ == "__main__":
    main()
