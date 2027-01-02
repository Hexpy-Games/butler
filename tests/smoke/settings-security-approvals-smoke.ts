// Public UI -> isolated Rust gateway, existing authority storage, stub models only.
import { captureCells, smokeCapture } from "../support/smoke-capture.ts";
import { strict as assert } from "node:assert";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { type Page, type Route } from "playwright";
import { launchSmokeBrowser } from "../support/smoke-browser.ts";
import { createNativeAppServer } from "../support/native-app-server.ts";
import { seedApprovalFixture } from "../support/authority-grant-fixture.ts";
import { APP_ADMIN_HEADER, requestSecurityRoute } from "../../packages/butler-app/client/electron/app-security-admin.mjs";
import { appCopy, setAppCopyLanguage } from "../../packages/butler-app/client/ui/src/app/copy.ts";
import type { GrantRecord } from "../../packages/butler-protocol/src/permission-grants.ts";

const before = process.env.BUTLER_APPROVALS_BEFORE === "1";
const output = resolve(process.env.BUTLER_SMOKE_SCREENSHOTS ?? `.tmp/security-approvals/${before ? "before" : "after"}`);
mkdirSync(output, { recursive: true });
const browser = await launchSmokeBrowser();
const section = (page: Page, id: string) => page.locator(`[data-settings-section-id="${id}"]`);
const rows = (page: Page) => section(page, "grants").locator('[data-test-class="grant-row"]');
const screenshots: string[] = [];
const renewClipping: string[] = [];

async function screenshot(page: Page, key: string, id: string) {
  if (!smokeCapture) return;
  console.log(`screenshot ${key} ${id} scroll`);
  const dialog = page.getByRole("alertdialog");
  await (await dialog.count() ? dialog : section(page, id)).scrollIntoViewIfNeeded({ timeout: 10_000 });
  console.log(`screenshot ${key} ${id} fonts`);
  await page.evaluate(async () => {
    await document.fonts.ready;
    await new Promise<void>(done => requestAnimationFrame(() => requestAnimationFrame(() => done())));
  });
  const path = join(output, `${key}-${id}.png`);
  console.log(`screenshot ${key} ${id} capture`);
  await page.screenshot({ path, animations: "allow", timeout: 10_000 }); screenshots.push(path);
}
async function sectionIds(page: Page) {
  return page.locator('[data-settings-section-id]').evaluateAll(nodes => nodes.map(node => node.getAttribute("data-settings-section-id")));
}
async function open(page: Page, url: string, name: string, width: number) {
  await page.setViewportSize({ width: 1280, height: 900 });
  if (before) {
    if (!page.url().startsWith(url)) {
    await page.goto(url, { waitUntil: "domcontentloaded" });
    const settings = page.getByRole("button", { name: appCopy.sidebar.settings, exact: true });
    const showSidebar = page.getByRole("button", { name: appCopy.titlebar.showLeftPanel, exact: true });
    await settings.or(showSidebar).first().waitFor();
    if (await showSidebar.isVisible()) await showSidebar.click();
    await settings.click();
    }
    await page.getByRole("button", { name, exact: true }).click();
  } else {
    const destination = new URL(url);
    destination.searchParams.set("settings", Object.entries(appCopy.settings.sections).find(([, label]) => label === name)![0]);
    if (page.url().startsWith(url)) await page.getByRole("button", { name, exact: true }).click();
    else await page.goto(destination.href, { waitUntil: "domcontentloaded" });
    await page.getByRole("heading", { name, exact: true }).waitFor();
  }
  await page.setViewportSize({ width, height: 900 });
}

async function runLocale(locale: "ko" | "en") {
    setAppCopyLanguage(locale);
    // Start after the daily scheduler boundary regardless of the host clock or timezone.
    const timezone = new Date().getUTCHours() < 12 ? "Etc/GMT-12" : "UTC";
    const server = await createNativeAppServer({ dailyJobs: "due", uiRoot: resolve(before ? ".tmp/security-before-ui" : "packages/butler-app/client/ui/dist"), config: { user: { name: "Smoke", language: locale } }, env: { BUTLER_APP_FOREGROUND_LEASE: "0", TZ: timezone } });
    const { secret } = JSON.parse(readFileSync(join(server.butlerData, "app/runtime/auth/local-admin.json"), "utf8"));
    const fixture = await seedApprovalFixture(server);
    const page = await browser.newPage({ viewport: { width: 1280, height: 900 } });
    const responses = { refusal: "", listState: "ready", always: undefined as GrantRecord[] | undefined, rejectRevoke: false, batchCalls: 0 };
    const pendingLoads = new Set<() => void>();
    const releaseLoading = () => { for (const done of pendingLoads) done(); pendingLoads.clear(); };
    const adminHeaders = { ...server.authHeaders, "x-butler-admin": secret };
    const routeApi = async (route: Route) => {
      const path = new URL(route.request().url()).pathname;
      if (path.startsWith("/events")) { await route.continue(); return; }
      if (path === "/authority-permissions") console.log(`grants response ${locale} ${responses.listState}`);
      if (path === "/authority-permissions" && responses.listState !== "ready") {
        if (responses.listState === "loading") await new Promise<void>(done => { pendingLoads.add(done); });
        if (responses.listState === "error") { await route.fulfill({ status: 503, json: { error: { code: "authority_unavailable", message: "INTERNAL TEST MESSAGE" } } }); return; }
        if (responses.listState === "empty") { await route.fulfill({ json: { data: { permissions: [] } } }); return; }
      }
      if (path === "/authority-permissions" && responses.always) {
        await route.fulfill({ status: 200, json: { protocol_version: "butler.app.v1", data: { permissions: responses.always } } }); return;
      }
      if (path === "/authority-permissions/revoke") {
        responses.batchCalls++;
        if (responses.rejectRevoke) { await route.fulfill({ status: 503, json: { error: { code: "authority_unavailable", message: "INTERNAL TEST MESSAGE" } } }); return; }
        if (responses.always) {
          const revoked = new Set(route.request().postDataJSON().grants.map((grant: GrantRecord) => grant.grant_ref));
          responses.always = responses.always.filter(grant => !revoked.has(grant.grant_ref));
        }
      }
      const headers = path === "/settings" || (path.startsWith("/security") || path.startsWith("/computers")) && !responses.refusal ? adminHeaders : server.authHeaders;
      await route.continue({ headers: { ...route.request().headers(), ...headers } });
    };
    async function configurePage() {
      await server.signIn(page);
      page.on("pageerror", error => console.error(`UI exception: ${error.message}`));
      page.on("response", response => { if (response.status() >= 400) console.log(`HTTP ${response.status()} ${new URL(response.url()).pathname}`); });
      await page.route(`${server.url}**`, routeApi);
    }
    await configurePage();
    // Each case has finished its assertions. Disarm canceled navigation callbacks before closing its context.
    async function freshPage(width: number) {
      releaseLoading();
      await page.unrouteAll({ behavior: "ignoreErrors" });
      await page.goto("about:blank", { waitUntil: "domcontentloaded" });
      await page.locator('[data-settings-section-id]').first().waitFor({ state: "detached" });
      await page.setViewportSize({ width, height: 900 });
      page.removeAllListeners("pageerror");
      page.removeAllListeners("response");
      await configurePage();
    }
    try {
      const listed = await server.api<{ permissions: GrantRecord[] }>("/authority-permissions");
      assert.equal(listed.permissions.length, 13);
      assert.equal(listed.permissions.filter(g => g.target === fixture.command).length, 2);
      assert(listed.permissions.some(g => g.session_title === "Files review"));
      const startupCycle = join(server.butlerData, "state/scheduler/consolidation-cycle.json");
      const deadline = Date.now() + 30_000;
      while (!existsSync(startupCycle) && Date.now() < deadline) await delay(100);
      assert(existsSync(startupCycle), "startup consolidation must finish before Settings interactions");
      // The scheduled startup briefing is intentional (#1242); Settings must add no model calls.
      const modelCallsBeforeSettings = server.stubModelCalls.length;
      for (const theme of captureCells(["light", "dark"])) for (const width of [1280, 375]) {
        await freshPage(width);
        await server.api("/settings", { method: "PATCH", headers: adminHeaders, body: JSON.stringify({ appearance_theme: theme }) });
        const key = `${locale}-${theme}-${width}`;
        console.log(`capture ${before ? "before" : "after"} ${key}`);
        await open(page, server.url, appCopy.settings.sections.general, width);
        if (!before) {
          const fields = await section(page, "conversation-input").locator('[data-setting-id]').evaluateAll(nodes => nodes.map(node => node.getAttribute("data-setting-id")));
          assert.equal(fields.at(-1), "plan-mode-default");
          const toggle = section(page, "conversation-input").getByRole("switch", { name: appCopy.settings.fields.planModeDefault, exact: true });
          const previous = await toggle.getAttribute("aria-checked") === "true";
          await Promise.all([page.waitForResponse(response => response.url().endsWith("/settings") && response.request().method() === "PATCH"), toggle.click()]);
          assert.equal((await server.api<{ plan_mode_default: boolean }>("/settings")).plan_mode_default, !previous);
          await page.getByText(appCopy.settings.saved, { exact: true }).waitFor({ state: "visible" });
          await page.mouse.move(0, 0);
          await page.getByText(appCopy.settings.saved, { exact: true }).waitFor({ state: "hidden" });
        }
        await screenshot(page, key, "conversation-input");
        if (!before) await screenshot(page, key, "default-permission");
        await open(page, server.url, appCopy.settings.sections.models, width);
        if (!before) assert.deepEqual(await sectionIds(page), ["butler-model", "backup-models", "image-models", "connected-accounts", "saved-keys", "my-subscriptions", "advanced-models"]);
        await screenshot(page, key, "butler-model");
        await screenshot(page, key, "saved-keys");
        if (before) await screenshot(page, key, "permissions");
        let renewCalls = 0;
        let canRenew = false;
        if (!before) {
          const vault = { unlock: "keychain", has_password: false, available: true, declined: false };
          await page.route(`${server.url}setup/butler-vault`, async route => {
            if (route.request().method() !== "GET") return await route.fallback();
            await route.fulfill({ json: { data: { ...vault, state: "locked", key_missing: true, can_renew: canRenew } } });
          });
          await page.route(`${server.url}setup/butler-vault/renew`, async route => {
            if (route.request().method() !== "POST") return await route.fallback();
            renewCalls++;
            await route.fulfill({ json: { data: { ...vault, state: "protected" } } });
          });
        }
        await open(page, server.url, appCopy.settings.sections.security, width);
        if (!before) {
          await page.getByRole("button", { name: fixture.command, exact: true }).waitFor();
          await section(page, "grants").getByText(appCopy.settings.grants.targetUnknown, { exact: true }).waitFor();
          assert.equal(await rows(page).count(), 12, "dedupe across same-title conversations");
          await section(page, "butler-vault").waitFor();
          assert.deepEqual(await sectionIds(page), ["butler-vault", "command-isolation", "allowed-folders", "grants"]);
          assert.equal(await section(page, "grants").getByText(appCopy.settings.grants.conversations(2), { exact: false }).count(), 1);
          const renewRow = section(page, "butler-vault").locator("[data-settings-field]").filter({
            hasText: appCopy.butlerVault.renewLabel,
          });
          const renew = renewRow.getByRole("button", { name: appCopy.butlerVault.renew, exact: true });
          const dialog = page.getByRole("alertdialog");
          await renew.waitFor();
          assert(await renew.isDisabled());
          await renew.evaluate((button: HTMLButtonElement) => button.click());
          assert.equal(await dialog.count(), 0);
          assert.equal(renewCalls, 0);
          await screenshot(page, `${key}-disabled`, "butler-vault");
          await renew.hover();
          const disabledReason = page.getByRole("tooltip").filter({ hasText: appCopy.settings.security.hostOnly });
          await disabledReason.waitFor({ state: "visible" });
          assert(await disabledReason.evaluate(node => node.scrollWidth <= node.clientWidth
            && node.scrollHeight <= node.clientHeight), `${key} renew tooltip text overflows`);
          canRenew = true;
          await page.goto(new URL("?settings=security", server.url).href, { waitUntil: "domcontentloaded" });
          await renew.waitFor();
          assert(await renew.isEnabled());
          await screenshot(page, key, "butler-vault");
          await renew.click();
          await dialog.getByRole("button", { name: appCopy.common.cancel, exact: true }).click();
          assert.equal(renewCalls, 0);
          await renew.click();
          await dialog.getByText(appCopy.butlerVault.renewMessage, { exact: true }).waitFor();
          for (const detail of appCopy.butlerVault.renewDetails) {
            await dialog.getByText(detail, { exact: true }).waitFor();
          }
          await dialog.getByText(appCopy.butlerVault.renewNote, { exact: true }).waitFor();
          await page.evaluate(async () => {
            await document.fonts.ready;
            await new Promise<void>(done => requestAnimationFrame(() => requestAnimationFrame(() => done())));
          });
          for (const [label, copy] of [
            ["last detail", appCopy.butlerVault.renewDetails.at(-1)!],
            ["note", appCopy.butlerVault.renewNote],
          ]) {
            const { overflow, scrollTop, scrollLeft } = await dialog.getByText(copy, { exact: true }).evaluate(node => {
              const scroll = node.closest<HTMLElement>('[data-scroll-fade="y"]');
              if (!scroll || !scroll.closest('[role="alertdialog"]')) throw new Error("Renew dialog scroll area not found");
              const bounds = scroll.getBoundingClientRect();
              const content = node.getBoundingClientRect();
              const style = getComputedStyle(scroll);
              const fade = (edge: "start" | "end") => style.maskImage === "none" ? 0 : Math.max(0,
                parseFloat(style.getPropertyValue(`--scroll-fade-${edge}`))
                - parseFloat(style.getPropertyValue("--scroll-fade-ring-room")));
              const overflow = Math.max(0, bounds.top + fade("start") - content.top,
                content.bottom - (bounds.bottom - fade("end")),
                bounds.left - content.left, content.right - bounds.right);
              return { overflow, scrollTop: scroll.scrollTop, scrollLeft: scroll.scrollLeft };
            });
            assert(scrollTop === 0 && scrollLeft === 0, `${key} renew dialog scrolled`);
            if (overflow > 0) renewClipping.push(`${key} renew dialog ${label} clipped by ${overflow.toFixed(2)} px`);
          }
          await screenshot(page, `${key}-renew`, "butler-vault");
          await dialog.getByRole("button", { name: appCopy.butlerVault.renew, exact: true }).click();
          await page.getByText(appCopy.butlerVault.renewed, { exact: true }).waitFor();
          await renewRow.waitFor({ state: "detached" });
          assert.equal(renewCalls, 1);
          await screenshot(page, key, "grants");
          const overflow = await section(page, "grants").evaluate(node => node.scrollWidth > node.clientWidth + 1);
          assert.equal(overflow, false, key);
          const target = page.getByRole("button", { name: /^src\/one.ts\s+src\/two.ts$/u });
          assert.equal(await target.getAttribute("aria-label"), "src/one.ts\nsrc/two.ts");
          await target.hover();
          await page.getByRole("tooltip").waitFor();
          assert.equal(await page.getByRole("tooltip").textContent(), "src/one.ts\nsrc/two.ts");
          await target.click(); assert.equal(await target.getAttribute("aria-expanded"), "true");
          assert((await target.textContent())?.includes("src/two.ts"));
          const search = page.getByRole("searchbox", { name: appCopy.settings.grants.search, exact: true });
          await search.fill("nonexistent"); await page.getByText(appCopy.settings.grants.noMatch, { exact: true }).waitFor();
          await search.fill("Files review"); assert.equal(await rows(page).count(), 4);
          await search.fill("");
          await page.getByRole("combobox", { name: appCopy.settings.grants.filter, exact: true }).selectOption("fileWrite");
          assert.equal(await rows(page).count(), 1);
          await page.getByRole("combobox", { name: appCopy.settings.grants.filter, exact: true }).selectOption("all");
        } else {
          await screenshot(page, key, "remote-access");
          await open(page, server.url, appCopy.settings.sections.privacy, width);
          await screenshot(page, key, "diagnostics");
        }
        await open(page, server.url, before ? appCopy.settings.sections.security : appCopy.settings.sections.devices, width);
        const remoteLabel = before
          ? (locale === "ko" ? "다른 컴퓨터에서 접속 허용" : "Allow access from other computers")
          : appCopy.settings.security.remoteAccess;
        const remote = section(page, "remote-access").getByRole("switch", { name: remoteLabel, exact: true });
        await remote.click();
        await section(page, "device-pairing").waitFor();
        await section(page, "security-advanced").getByRole("button").click();
        await page.getByPlaceholder(appCopy.settings.security.hostPlaceholder).waitFor();
        if (!before && theme === "light") {
          const advanced = section(page, "security-advanced");
          const copy = appCopy.settings.security;
          const appHost = "app.example.test";
          const contentHost = "content.example.test";
          const hostInput = advanced.getByPlaceholder(copy.hostPlaceholder);
          const contentInput = advanced.getByPlaceholder(copy.contentHostPlaceholder);
          await hostInput.fill(appHost);
          await hostInput.press("Enter");
          await advanced.getByText(appHost, { exact: true }).waitFor();

          let patches = 0;
          const countPatch = (request: import("playwright").Request) => {
            if (request.method() === "PATCH" && new URL(request.url()).pathname === "/settings") patches++;
          };
          page.on("request", countPatch);
          await contentInput.fill(appHost);
          await contentInput.press("Enter");
          await advanced.getByText(copy.sameHost, { exact: true }).waitFor();
          page.off("request", countPatch);
          assert.equal(patches, 0);
          await screenshot(page, `${key}-same-host`, "security-advanced");

          await contentInput.fill(contentHost);
          await contentInput.press("Enter");
          await advanced.getByText(contentHost, { exact: true }).waitFor();
          for (const host of [appHost, contentHost]) {
            await advanced.getByRole("button", { name: copy.removeHost(host), exact: true }).click();
            await advanced.getByText(host, { exact: true }).waitFor({ state: "hidden" });
          }
        }
        if (!before) assert.deepEqual(await sectionIds(page), ["remote-access", "device-pairing", "paired-devices", "security-advanced"]);
        await screenshot(page, `${key}-enabled`, "remote-access");
        await screenshot(page, `${key}-enabled`, before ? "allowed-hosts" : "security-advanced");
        await remote.click();
        await section(page, "device-pairing").waitFor({ state: "hidden" });
      }
      if (!before) {
        for (const code of ["loopback_required", "admin_credential_required", "test_error"]) {
          console.log(`refused ${locale} ${code}`);
          responses.refusal = code;
          await freshPage(375);
          // Register the refusal before navigation, with a fixed response for this case.
          await page.route(`${server.url}security`, async route => {
            if (code === "admin_credential_required") await route.continue({ headers: { ...route.request().headers(), ...server.authHeaders } });
            else await route.fulfill({ status: code === "loopback_required" ? 403 : 500, json: { error: { code, message: "INTERNAL TEST MESSAGE" } } });
          });
          const denied = page.waitForResponse(response => new URL(response.url()).pathname === "/security");
          await open(page, server.url, appCopy.settings.sections.devices, 375);
          assert.equal((await denied).status(), code === "test_error" ? 500 : 403);
          const refusedMessage = code === "loopback_required" ? appCopy.settings.security.hostOnly : code === "admin_credential_required" ? appCopy.settings.security.adminRequired : appCopy.settings.sectionState.error;
          await section(page, "remote-access").getByText(refusedMessage, { exact: true }).waitFor();
          assert.deepEqual(await sectionIds(page), ["remote-access"]);
          await screenshot(page, `${locale}-refused-${code}`, "remote-access");
          await open(page, server.url, appCopy.settings.sections.security, 375);
          await page.getByRole("button", { name: fixture.command, exact: true }).waitFor();
        }
        responses.refusal = "";
        for (const state of ["loading", "error", "empty"]) {
          console.log(`grants state ${locale} ${state}`);
          responses.listState = state;
          await freshPage(1280);
          let entered!: () => void;
          const intercepted = new Promise<void>(done => { entered = done; });
          // Pin this case before navigation; earlier route callbacks must not choose its response.
          await page.route(`${server.url}authority-permissions`, async route => {
            if (state === "loading") {
              await new Promise<void>(done => { pendingLoads.add(done); entered(); });
              await route.continue({ headers: { ...route.request().headers(), ...server.authHeaders } });
            } else {
              entered();
              await route.fulfill(state === "error"
                ? { status: 503, json: { error: { code: "authority_unavailable", message: "INTERNAL TEST MESSAGE" } } }
                : { json: { data: { permissions: [] } } });
            }
          });
          const requested = page.waitForRequest(request => new URL(request.url()).pathname === "/authority-permissions");
          await open(page, server.url, appCopy.settings.sections.security, 1280);
          await requested;
          await intercepted;
          const message = state === "loading" ? appCopy.settings.sectionState.loading : state === "error" ? appCopy.settings.grants.loadFailed : appCopy.settings.grants.empty;
          if (state === "loading") {
            await section(page, "grants").locator('[data-slot="settings-section-skeleton"]').waitFor();
          } else await section(page, "grants").getByText(message, { exact: true }).waitFor();
          if (state === "loading") { responses.listState = "ready"; releaseLoading(); await rows(page).first().waitFor(); }
          await page.unroute(`${server.url}authority-permissions`);
        }
        responses.listState = "ready";
        console.log(`revoke ${locale}`);
        await open(page, `${server.url}?settings=privacy`, appCopy.settings.sections.security, 1280);
        await page.goto(`${server.url}?settings=privacy`, { waitUntil: "domcontentloaded" });
        await section(page, "grants").waitFor();
        const navigationSearch = page.getByRole("searchbox", { name: appCopy.settings.searchLabel });
        await navigationSearch.fill(locale === "ko" ? "개인정보" : "privacy");
        await page.getByRole("button", { name: appCopy.settings.sections.security, exact: true }).waitFor();
        await navigationSearch.fill(locale === "ko" ? "API 키" : "API keys");
        assert.equal(await page.getByRole("button", { name: appCopy.settings.sections.models, exact: true }).count(), 1);
        await navigationSearch.fill("");
        await open(page, server.url, appCopy.settings.sections.security, 1280);
        const grouped = rows(page).filter({ has: page.getByRole("button", { name: fixture.command, exact: true }) });
        responses.rejectRevoke = true;
        await grouped.getByRole("button", { name: appCopy.settings.grants.revoke, exact: true }).click();
        await page.getByText(appCopy.settings.grants.revokeFailed, { exact: true }).waitFor(); assert.equal(await grouped.count(), 1);
        responses.rejectRevoke = false;
        const calls = responses.batchCalls;
        await grouped.getByRole("button", { name: appCopy.settings.grants.revoke, exact: true }).click();
        await page.getByText(appCopy.settings.grants.revoked, { exact: true }).waitFor();
        assert.equal(responses.batchCalls, calls + 1);
        const remaining = await server.api<{ permissions: GrantRecord[] }>("/authority-permissions");
        assert.equal(remaining.permissions.length, 11); assert(remaining.permissions.every(g => g.target !== fixture.command));
        // Reserved future scope: response fixture only, storage still conversation.
        for (const width of [375, 1280]) {
          console.log(`confirm ${locale} ${width}`);
          responses.always = (await server.api<{ permissions: GrantRecord[] }>("/authority-permissions")).permissions;
          responses.always[0].scope = "always";
          await freshPage(width);
          await page.goto(`${server.url}?settings=security`, { waitUntil: "domcontentloaded" });
          await section(page, "grants").getByText(appCopy.settings.grants.scope.always, { exact: true }).waitFor();
          const alwaysRow = rows(page).filter({ hasText: appCopy.settings.grants.scope.always });
          const oldCalls = responses.batchCalls;
          await alwaysRow.getByRole("button", { name: appCopy.settings.grants.revoke, exact: true }).click();
          await page.getByRole("alertdialog").getByRole("button", { name: appCopy.common.cancel, exact: true }).click();
          assert.equal(responses.batchCalls, oldCalls);
          await alwaysRow.getByRole("button", { name: appCopy.settings.grants.revoke, exact: true }).click();
          await screenshot(page, `${locale}-confirm-${width}`, "grants");
          await Promise.all([page.waitForResponse(response => response.url().endsWith("/authority-permissions/revoke")), page.getByRole("alertdialog").getByRole("button", { name: appCopy.settings.grants.revoke, exact: true }).click()]);
          assert.equal(responses.batchCalls, oldCalls + 1);
          await alwaysRow.waitFor({ state: "hidden" });
        }
        assert.equal(await page.getByText("INTERNAL TEST MESSAGE", { exact: true }).count(), 0);
      }
      assert.equal(server.stubModelCalls.length, modelCallsBeforeSettings);
      console.log(JSON.stringify({ locale, modelCallsBeforeSettings, modelCallsAfterSettings: server.stubModelCalls.length, settingsModelCalls: server.stubModelCalls.length - modelCallsBeforeSettings }));
    } catch (error) { console.error(error); await page.screenshot({ path: join(output, `${locale}-failure.png`), animations: "allow", timeout: 10_000 }); console.error(error); throw error; }
    finally { releaseLoading(); try { await page.unrouteAll({ behavior: "ignoreErrors" }); await page.goto("about:blank", { waitUntil: "commit" }); await page.close(); } finally { await server.stop(); } }
}
try {
  if (!before) {
    const adminCredential = "stub-admin";
    let sentAdmin = false;
    await requestSecurityRoute({ route: "renewButlerVault" }, {
      ensureReady: async () => {},
      serverUrl: "http://127.0.0.1",
      authHeaders: () => ({}),
      adminCredential,
      fetch: async (_url, init) => {
        sentAdmin = new Headers(init.headers).get(APP_ADMIN_HEADER) === adminCredential;
        return Response.json({ protocol_version: "butler.app.v1", data: {} });
      },
    });
    assert(sentAdmin, "Vault renewal must carry the app admin header");
  }
  for (const locale of ["ko", "en"] as const) await runLocale(locale);
  assert.equal(renewClipping.length, 0, renewClipping.join("\n"));
  console.log(JSON.stringify({ ok: true, before, locales: ["ko", "en"], widths: [375, 1280], screenshots: screenshots.length, settingsModelCalls: 0 }));
} finally { await browser.close(); }
