#!/usr/bin/env python3
"""Headless Microsoft Edge end-to-end verifier for XMapSeek built web UI."""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import sys
import tempfile
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

from playwright.sync_api import Locator, Page, sync_playwright


DOM_HYGIENE_JS = """() => {
  const root = document.documentElement;
  const body = document.body;
  const shell = document.querySelector('[data-testid="xmapseek-shell"]');
  const pop = document.querySelector('.pop');
  const bareSelects = document.querySelectorAll('select').length;
  const bareChecks = document.querySelectorAll('input[type="checkbox"], input[type="radio"]').length;
  const bareButtons = Array.from(document.querySelectorAll('button')).filter(
    (b) => !b.className || b.className.trim() === ''
  ).length;
  const brokenImages = Array.from(document.querySelectorAll('img')).filter(
    (img) => !img.complete || img.naturalWidth === 0
  ).length;
  return {
    innerWidth: window.innerWidth,
    innerHeight: window.innerHeight,
    docScrollWidth: root.scrollWidth,
    docClientWidth: root.clientWidth,
    bodyScrollWidth: body ? body.scrollWidth : 0,
    bodyClientWidth: body ? body.clientWidth : 0,
    shellScrollWidth: shell ? shell.scrollWidth : 0,
    shellClientWidth: shell ? shell.clientWidth : 0,
    popScrollWidth: pop ? pop.scrollWidth : 0,
    popClientWidth: pop ? pop.clientWidth : 0,
    bareSelects,
    bareChecks,
    bareButtons,
    brokenImages,
  };
}"""


def find_repo_root() -> Path:
    return Path(__file__).resolve().parents[4]


def check_http_ready(url: str) -> tuple[bool, int | None, str | None]:
    try:
        req = urllib.request.Request(url, method="GET")
        with urllib.request.urlopen(req, timeout=5) as resp:
            body = resp.read().decode("utf-8", errors="replace")
            return resp.status == 200 and "XMapSeek" in body, resp.status, None
    except urllib.error.URLError as exc:
        return False, None, str(exc)


def check_build_freshness(repo_root: Path) -> dict[str, Any]:
    dist_index = repo_root / "dist" / "index.html"
    exe_path = repo_root / "src-tauri" / "target" / "release" / "xmapseek.exe"
    src_dir = repo_root / "src"
    rust_src_dir = repo_root / "src-tauri" / "src"

    latest_src = max(
        (p.stat().st_mtime for p in src_dir.rglob("*") if p.is_file()),
        default=0.0,
    )
    latest_rust = max(
        (p.stat().st_mtime for p in rust_src_dir.rglob("*") if p.is_file()),
        default=0.0,
    )
    dist_mtime = dist_index.stat().st_mtime if dist_index.exists() else 0.0
    exe_mtime = exe_path.stat().st_mtime if exe_path.exists() else 0.0

    return {
        "distExists": dist_index.exists(),
        "distFresh": dist_index.exists() and dist_mtime >= latest_src,
        "exeExists": exe_path.exists(),
        "exePath": str(exe_path),
        "exeSizeBytes": exe_path.stat().st_size if exe_path.exists() else 0,
        "exeNewerThanDistAndRust": exe_path.exists() and exe_mtime >= max(dist_mtime, latest_rust),
        "realCorpusExists": Path(os.environ.get("XMS_REAL_CORPUS", r"C:\xmind_doc")).exists(),
        "gitleaksAvailable": shutil.which("gitleaks") is not None,
    }


def assert_hygiene(page: Page, label: str, hygiene_log: list[dict[str, Any]]) -> None:
    metrics = page.evaluate(DOM_HYGIENE_JS)
    metrics["stage"] = label
    hygiene_log.append(metrics)

    assert metrics["bareSelects"] == 0, f"[{label}] Found bare <select>: {metrics}"
    assert metrics["bareChecks"] == 0, f"[{label}] Found bare checkbox/radio: {metrics}"
    assert metrics["bareButtons"] == 0, f"[{label}] Found unclassed <button>: {metrics}"
    assert metrics["brokenImages"] == 0, f"[{label}] Found broken <img>: {metrics}"
    assert metrics["docScrollWidth"] <= metrics["docClientWidth"], (
        f"[{label}] Document horizontal overflow: {metrics['docScrollWidth']} > {metrics['docClientWidth']}"
    )
    assert metrics["shellScrollWidth"] <= metrics["shellClientWidth"], (
        f"[{label}] Shell horizontal overflow: {metrics['shellScrollWidth']} > {metrics['shellClientWidth']}"
    )
    if metrics["popClientWidth"] > 0:
        assert metrics["popScrollWidth"] <= metrics["popClientWidth"], (
            f"[{label}] Settings popover overflow: {metrics['popScrollWidth']} > {metrics['popClientWidth']}"
        )


def assert_menu_in_viewport(
    menu: Locator,
    viewport_width: int,
    viewport_height: int,
    label: str,
) -> None:
    menu.evaluate(
        """async (el) => {
          await Promise.all(
            el.getAnimations({ subtree: true }).map((animation) =>
              animation.finished.catch(() => undefined)
            )
          );
          await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
        }"""
    )
    box = menu.bounding_box()
    assert box is not None, f"[{label}] Context menu has no bounding box"
    assert box["x"] >= 7.5 and box["y"] >= 7.5, f"[{label}] Context menu clipped at origin: {box}"
    assert box["x"] + box["width"] <= viewport_width - 7.5, (
        f"[{label}] Context menu clipped on right: {box} in {viewport_width}x{viewport_height}"
    )
    assert box["y"] + box["height"] <= viewport_height - 7.5, (
        f"[{label}] Context menu clipped on bottom: {box} in {viewport_width}x{viewport_height}"
    )


def run_doctor(url: str, repo_root: Path) -> dict[str, Any]:
    http_ok, status_code, http_err = check_http_ready(url)
    freshness = check_build_freshness(repo_root)
    dom_ok = False
    dom_err: str | None = None

    if http_ok:
        with sync_playwright() as p:
            browser = p.chromium.launch(channel="msedge", headless=True)
            context = browser.new_context(viewport={"width": 960, "height": 640})
            page = context.new_page()
            try:
                page.goto(url, wait_until="networkidle", timeout=15000)
                page.locator('[data-testid="xmapseek-shell"]').wait_for(timeout=10000)
                page.get_by_role("heading", name="敲几个字，直达那根枝杈").wait_for(timeout=10000)
                page.get_by_text("已收录").wait_for(timeout=10000)
                dom_ok = True
            except Exception as exc:
                dom_err = str(exc)
            finally:
                context.close()
                browser.close()

    return {
        "ok": http_ok and dom_ok,
        "url": url,
        "httpOk": http_ok,
        "httpStatus": status_code,
        "httpError": http_err,
        "domOk": dom_ok,
        "domError": dom_err,
        "artifacts": freshness,
    }


def run_e2e(url: str, out_dir: Path, repo_root: Path) -> dict[str, Any]:
    out_dir.mkdir(parents=True, exist_ok=True)
    console_errors: list[str] = []
    page_errors: list[str] = []
    failed_requests: list[str] = []
    http_errors: list[str] = []
    dialogs_seen: list[str] = []
    hygiene_log: list[dict[str, Any]] = []
    steps_passed: list[str] = []

    with sync_playwright() as p:
        browser = p.chromium.launch(channel="msedge", headless=True)
        context = browser.new_context(viewport={"width": 960, "height": 640})
        page = context.new_page()

        page.on(
            "console",
            lambda msg: console_errors.append(msg.text) if msg.type == "error" else None,
        )
        page.on("pageerror", lambda err: page_errors.append(str(err)))
        page.on(
            "requestfailed",
            lambda req: failed_requests.append(f"{req.method} {req.url}: {req.failure}"),
        )
        page.on(
            "response",
            lambda resp: http_errors.append(f"{resp.status} {resp.url}")
            if resp.status >= 400
            else None,
        )
        page.on(
            "dialog",
            lambda dlg: (dialogs_seen.append(f"{dlg.type}:{dlg.message}"), dlg.dismiss()),
        )

        # 1. Home standby state
        page.goto(url, wait_until="networkidle", timeout=15000)
        page.locator('[data-testid="xmapseek-shell"]').wait_for(timeout=10000)
        page.get_by_role("heading", name="敲几个字，直达那根枝杈").wait_for(timeout=10000)
        page.get_by_text("已收录 2 份导图 · 来自 1 个目录").wait_for(timeout=10000)
        page.get_by_text("清空搜索").wait_for(timeout=10000)
        # Empty-state Escape must keep shell visible
        page.keyboard.press("Escape")
        assert page.locator('[data-testid="xmapseek-shell"]').is_visible()
        assert_hygiene(page, "home-960x640", hygiene_log)
        page.screenshot(path=str(out_dir / "home.png"))
        steps_passed.append("home-standby")

        # 2. Pinyin initials search & local branch preview
        search_box = page.get_by_role("textbox", name="搜索思维导图")
        search_box.fill("swdt")
        listbox = page.get_by_role("listbox", name="检索结果")
        listbox.wait_for(timeout=10000)
        listbox.get_by_text("思维导图节点展平").wait_for(timeout=10000)
        preview = page.get_by_role("complementary", name="枝杈预览")
        preview.get_by_text("思维导图节点展平").wait_for(timeout=10000)
        assert_hygiene(page, "search-pinyin-960x640", hygiene_log)
        page.screenshot(path=str(out_dir / "search-preview.png"))
        steps_passed.append("search-pinyin-and-local-preview")

        # 3. Notes substring highlight & mode switch
        search_box.fill("FastAPI")
        listbox.get_by_text("思维导图节点展平").wait_for(timeout=10000)
        page.locator(".row__snippet .hl", has_text="FastAPI").wait_for(timeout=10000)
        mode_group = page.get_by_role("radiogroup", name="检索模式")
        mode_group.get_by_role("radio", name="精确").click()
        assert mode_group.get_by_role("radio", name="精确").get_attribute("aria-checked") == "true"
        mode_group.get_by_role("radio", name="混合").click()
        assert mode_group.get_by_role("radio", name="混合").get_attribute("aria-checked") == "true"
        page.get_by_text(re.compile(r"共 \d+ 处命中")).wait_for(timeout=10000)
        steps_passed.append("search-notes-and-mode-switch")

        # 4. Multi-hit navigation: hover must NOT steal focus; click locks selection; inline quick buttons
        search_box.fill("检索")
        options = listbox.get_by_role("option")
        options.nth(1).wait_for(timeout=10000)
        assert options.nth(0).get_attribute("aria-selected") == "true"
        first_title = options.nth(0).locator(".row__title").inner_text()
        second_title = options.nth(1).locator(".row__title").inner_text()

        # Hover over row 1 -> row 0 MUST remain selected and preview MUST stay on row 0
        options.nth(1).hover()
        page.mouse.move(
            options.nth(1).bounding_box()["x"] + 80,
            options.nth(1).bounding_box()["y"] + 16,
        )
        assert options.nth(0).get_attribute("aria-selected") == "true"
        assert options.nth(1).get_attribute("aria-selected") == "false"
        preview.locator(".tr--focus .tr__title").get_by_text(first_title).wait_for(timeout=5000)

        # Left-click row 1 -> locks selection on row 1 even after mouse moves elsewhere
        options.nth(1).click()
        assert options.nth(1).get_attribute("aria-selected") == "true"
        preview.locator(".tr--focus .tr__title").get_by_text(second_title).wait_for(timeout=5000)
        page.locator("footer.actions").hover()
        assert options.nth(1).get_attribute("aria-selected") == "true"

        # Inline mini quick button on hovered row 0 (while row 1 is selected): copies row 0 without stealing selection
        options.nth(0).hover()
        options.nth(0).get_by_role("button", name=re.compile(r"^复制「.+」分支$")).click()
        page.get_by_role("status").get_by_text(f"已复制「{first_title}」整条分支").wait_for(timeout=10000)
        assert options.nth(1).get_attribute("aria-selected") == "true"

        # Inline mini open button on row 1 & double-click open
        options.nth(1).get_by_role("button", name=re.compile(r"^在 XMind 中打开「.+」$")).click()
        page.get_by_role("status").get_by_text(re.compile(r"已在 XMind 中打开")).wait_for(timeout=10000)
        assert page.locator('[data-testid="xmapseek-shell"]').is_visible()

        # Keyboard ArrowUp/ArrowDown & outline view toggle
        page.keyboard.press("ArrowUp")
        assert options.nth(0).get_attribute("aria-selected") == "true"
        page.keyboard.press("ArrowDown")
        assert options.nth(1).get_attribute("aria-selected") == "true"
        page.keyboard.press("ArrowUp")
        assert options.nth(0).get_attribute("aria-selected") == "true"

        view_group = page.get_by_role("radiogroup", name="预览视图")
        view_group.get_by_role("radio", name="整图大纲").click()
        page.locator(".outline__sheet-title", has_text="系统总览").wait_for(timeout=10000)
        assert_hygiene(page, "outline-960x640", hygiene_log)
        page.screenshot(path=str(out_dir / "outline.png"))
        view_group.get_by_role("radio", name="局部枝杈").click()
        steps_passed.append("hover-no-steal-click-lock-inline-and-outline")

        # 5. Copy branch & open file actions (ActionBar) + double click + recent query persistence
        actions_bar = page.locator("footer.actions")
        actions_bar.get_by_role("button", name=re.compile(r"复制分支")).click()
        page.get_by_role("status").get_by_text(re.compile(r"已复制「.+」整条分支")).wait_for(timeout=10000)
        actions_bar.get_by_role("button", name=re.compile(r"在 XMind 打开")).click()
        page.get_by_role("status").get_by_text(re.compile(r"已在 XMind 中打开")).wait_for(timeout=10000)
        options.nth(0).dblclick()
        page.get_by_role("status").get_by_text(re.compile(r"已在 XMind 中打开")).wait_for(timeout=10000)
        steps_passed.append("copy-and-open-actions")

        # 6. Scope capsule filtering & empty state & Escape layered clear
        scope_group = page.get_by_role("group", name="检索范围")
        scope_group.get_by_role("button", name=re.compile(r"根目录文件")).click()
        page.get_by_role("heading", name="没找到「检索」").wait_for(timeout=10000)
        scope_group.get_by_role("button", name="全部").click()
        listbox.wait_for(timeout=10000)

        search_box.fill("不存在的关键词xyz")
        page.get_by_role("heading", name="没找到「不存在的关键词xyz」").wait_for(timeout=10000)
        page.keyboard.press("Escape")
        page.get_by_role("heading", name="敲几个字，直达那根枝杈").wait_for(timeout=10000)
        page.get_by_text("最近搜过").wait_for(timeout=10000)
        steps_passed.append("scope-empty-escape-recent")

        # 7. Result row 3-group context menu (viewport-clamped, Esc close, reveal, copy formats, filter & exclude)
        search_box.fill("检索")
        options.nth(1).wait_for(timeout=10000)
        assert options.nth(0).get_attribute("aria-selected") == "true"
        row1_box = options.nth(1).bounding_box()
        assert row1_box is not None
        # Right-click near right edge of row 1 -> auto-locks row 1 and opens menu without clipping
        options.nth(1).click(button="right", position={"x": max(10, row1_box["width"] - 20), "y": 14})
        assert options.nth(1).get_attribute("aria-selected") == "true"
        ctx_menu = page.get_by_role("menu", name="结果操作菜单")
        ctx_menu.wait_for(timeout=10000)
        assert ctx_menu.get_by_role("group", name="打开与定位").is_visible()
        assert ctx_menu.get_by_role("group", name="多格式复制").is_visible()
        assert ctx_menu.get_by_role("group", name="筛选与屏蔽").is_visible()
        assert_menu_in_viewport(ctx_menu, 960, 640, "result-menu-960x640")

        # Esc closes context menu without clearing search query
        page.keyboard.press("Escape")
        ctx_menu.wait_for(state="detached", timeout=10000)
        assert search_box.input_value() == "检索"

        # Reveal in file manager (friendly mock toast)
        options.nth(1).click(button="right")
        ctx_menu.wait_for(timeout=10000)
        ctx_menu.get_by_role("menuitem", name="在资源管理器中显示文件").click()
        page.get_by_role("status").get_by_text(re.compile(r"浏览器预览模式|资源管理器")).wait_for(timeout=10000)

        # Copy node title & breadcrumb & full path (toast appears cleanly)
        options.nth(1).click(button="right")
        ctx_menu.wait_for(timeout=10000)
        ctx_menu.get_by_role("menuitem", name="复制当前节点标题").click()
        page.get_by_role("status").get_by_text(re.compile(r"已复制节点标题|写入剪贴板失败")).wait_for(timeout=10000)

        # Filter to directory capsule via context menu
        options.nth(1).click(button="right")
        ctx_menu.wait_for(timeout=10000)
        ctx_menu.get_by_role("menuitem", name="仅看所属目录的结果").click()
        assert "is-on" in (scope_group.get_by_role("button", name=re.compile(r"架构设计")).get_attribute("class") or "")
        scope_group.get_by_role("button", name="全部").click()

        # Context-menu exclusion on capsule & restore
        scope_group.get_by_role("button", name=re.compile(r"架构设计")).click(button="right")
        scope_menu = page.get_by_role("menu")
        scope_menu.wait_for(timeout=10000)
        assert_menu_in_viewport(scope_menu, 960, 640, "scope-menu-960x640")
        scope_menu.get_by_role("menuitem", name="屏蔽「架构设计」目录").click()
        search_box.fill("swdt")
        page.get_by_role("heading", name="没找到「swdt」").wait_for(timeout=10000)

        scope_group.get_by_role("button", name=re.compile(r"已屏蔽")).click()
        restore_dlg = page.get_by_role("dialog", name="恢复已屏蔽项目")
        restore_dlg.wait_for(timeout=10000)
        restore_dlg.get_by_role("button", name="恢复").click()
        listbox.get_by_text("思维导图节点展平").wait_for(timeout=10000)
        page.keyboard.press("Escape")
        steps_passed.append("context-menu-exclusion-and-restore")

        # 8. Settings popover: dirs, prefs, semantic + narrow viewport check
        page.get_by_role("button", name="目录与选项（Ctrl+,）").click()
        dlg = page.get_by_role("dialog", name="设置与管理")
        dlg.wait_for(timeout=10000)
        assert_hygiene(page, "settings-dirs-960x640", hygiene_log)

        # Add & remove temporary mock dir
        dlg.get_by_role("textbox", name="目录路径").fill("C:/Temp/VerifyMaps")
        dlg.get_by_role("textbox", name="目录别名").fill("临时测试")
        dlg.get_by_role("button", name="添加").click()
        dlg.get_by_text("临时测试").wait_for(timeout=10000)
        temp_row = dlg.locator("li.dir", has_text="临时测试")
        temp_row.get_by_role("button", name="移除目录").click()
        temp_row.get_by_role("button", name="确认移除").click()
        temp_row.wait_for(state="detached", timeout=10000)

        # Prefs tab: verify autoHide defaults OFF + toggle locate switch -> verify ActionBar label -> toggle back
        tabs = dlg.get_by_role("radiogroup", name="设置分类")
        tabs.get_by_role("radio", name="快捷键与选项").click()
        dlg.get_by_text("xms.ipc 1.0.0").wait_for(timeout=10000)
        autohide_sw = dlg.get_by_role("switch", name="用完自动收起")
        assert autohide_sw.get_attribute("aria-checked") == "false"
        locate_sw = dlg.get_by_role("switch", name="打开时定位到枝杈")
        locate_sw.click()
        assert locate_sw.get_attribute("aria-checked") == "true"
        page.get_by_role("button", name=re.compile(r"打开并定位")).wait_for(timeout=10000)
        locate_sw.click()
        assert locate_sw.get_attribute("aria-checked") == "false"

        # Semantic tab: ONNX + OpenAI consent & write-only key guard
        tabs.get_by_role("radio", name="语义检索").click()
        sem_group = dlg.get_by_role("radiogroup", name="语义提供方")
        sem_group.get_by_role("radio", name="本地模型").click()
        dlg.get_by_text("轻量极速").wait_for(timeout=10000)
        assert_hygiene(page, "settings-semantic-960x640", hygiene_log)
        page.screenshot(path=str(out_dir / "settings-semantic.png"))

        sem_group.get_by_role("radio", name="OpenAI").click()
        dlg.get_by_role("button", name="启用接口").click()
        page.get_by_role("status").get_by_text(re.compile(r"同意|确认")).wait_for(timeout=10000)
        key_input = dlg.locator('input[type="password"]')
        key_input.fill("sk-mock-verify-only")
        dlg.get_by_role("button", name="存入").click()
        dlg.get_by_text("钥匙串已存").wait_for(timeout=10000)
        dlg.get_by_role("button", name="清除").click()
        dlg.get_by_text("未配置密钥").wait_for(timeout=10000)
        sem_group.get_by_role("radio", name="关闭").click()

        # Close settings with Escape
        page.keyboard.press("Escape")
        dlg.wait_for(state="detached", timeout=10000)
        steps_passed.append("settings-dirs-prefs-semantic")

        # 9. Narrow <720px viewport check (640x640) + context menu viewport clamp near bottom/right
        page.set_viewport_size({"width": 640, "height": 640})
        search_box.fill("swdt")
        listbox.get_by_text("思维导图节点展平").wait_for(timeout=10000)
        narrow_row = listbox.get_by_role("option").first
        narrow_box = narrow_row.bounding_box()
        assert narrow_box is not None
        narrow_row.click(
            button="right",
            position={"x": max(10, narrow_box["width"] - 20), "y": max(6, narrow_box["height"] - 8)},
        )
        narrow_menu = page.get_by_role("menu", name="结果操作菜单")
        narrow_menu.wait_for(timeout=10000)
        assert_menu_in_viewport(narrow_menu, 640, 640, "result-menu-640x640")
        page.keyboard.press("Escape")
        narrow_menu.wait_for(state="detached", timeout=10000)
        assert_hygiene(page, "narrow-640x640", hygiene_log)
        page.screenshot(path=str(out_dir / "narrow-640.png"))
        steps_passed.append("responsive-640x640")

        # Write ARIA/control summary snapshot
        aria_lines = [
            f"title={page.title()}",
            f"url={page.url}",
            f"textbox={search_box.get_attribute('aria-label')}",
            f"listbox_options={listbox.get_by_role('option').count()}",
            f"preview_visible={preview.is_visible()}",
            f"steps_passed={','.join(steps_passed)}",
        ]
        (out_dir / "aria-snapshot.txt").write_text("\n".join(aria_lines) + "\n", encoding="utf-8")

        context.close()
        browser.close()

    assert not console_errors, f"Console errors observed: {console_errors}"
    assert not page_errors, f"Page errors observed: {page_errors}"
    assert not failed_requests, f"Failed requests observed: {failed_requests}"
    assert not http_errors, f"HTTP >=400 responses observed: {http_errors}"
    assert not dialogs_seen, f"Native alert/confirm/prompt dialogs observed: {dialogs_seen}"

    report = {
        "ok": True,
        "url": url,
        "stepsPassed": steps_passed,
        "consoleErrors": console_errors,
        "pageErrors": page_errors,
        "failedRequests": failed_requests,
        "httpErrors": http_errors,
        "dialogsSeen": dialogs_seen,
        "hygieneChecks": hygiene_log,
        "artifacts": check_build_freshness(repo_root),
    }
    (out_dir / "report.json").write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    return report


def main() -> int:
    parser = argparse.ArgumentParser(description="Verify XMapSeek built web UI with headless Edge")
    parser.add_argument("--url", default="http://127.0.0.1:4173", help="Preview server URL")
    parser.add_argument(
        "--out-dir",
        default=str(Path(tempfile.gettempdir()) / "xmapseek-verify"),
        help="Directory for screenshots and report.json (outside repo)",
    )
    parser.add_argument("--doctor", action="store_true", help="Run read-only readiness check only")
    args = parser.parse_args()

    repo_root = find_repo_root()
    if args.doctor:
        res = run_doctor(args.url, repo_root)
        print(json.dumps(res, ensure_ascii=False, indent=2))
        return 0 if res["ok"] else 1

    res = run_e2e(args.url, Path(args.out_dir), repo_root)
    print(json.dumps(res, ensure_ascii=False, indent=2))
    return 0 if res["ok"] else 1


if __name__ == "__main__":
    sys.exit(main())
