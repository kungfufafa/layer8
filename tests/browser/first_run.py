"""Run with Python Playwright against a fresh disposable Layer8 on a loopback port."""

import argparse
import re
import secrets

from playwright.sync_api import expect, sync_playwright


def first_run(page, base):
    page.route("**/*", lambda route: route.continue_()
               if route.request.url.startswith((base + "/", "data:", "blob:")) else route.abort())
    page.goto(base + "/")
    expect(page).to_have_url(base + "/setup")
    expect(page.get_by_role("heading", name="Buat akun pertama")).to_be_visible()
    page.locator("#name").fill("Test Admin")
    page.locator("#email").fill("admin@example.test")
    password = secrets.token_urlsafe(24)
    confirmation = page.locator("#password_confirmation")
    submit = page.get_by_role("button", name="Buat akun", exact=True)
    for value, message in [
        ("", "Ulangan password wajib diisi."),
        (password + "x", "Ulangan password harus sama dengan password."),
    ]:
        page.locator("#password").fill(password)
        confirmation.fill(value)
        submit.click()
        expect(page.get_by_role("alert").filter(has_text=message)).to_be_visible()
        expect(confirmation).to_have_accessible_description(message)
        expect(confirmation).to_have_attribute("aria-invalid", "true")
        expect(page.locator("#password")).to_have_attribute("aria-invalid", "false")

    page.locator("#password").fill(password)
    confirmation.fill(password)
    submit.click()
    expect(page).to_have_url(base + "/onboarding")
    page.get_by_role("button", name="Mulai", exact=True).click()
    expect(page.get_by_role("heading", name="Di mana domain atau server Anda?")).to_be_visible()
    page.get_by_role("button", name="Lewati panduan", exact=True).click()
    expect(page.get_by_role("heading", name="Beranda")).to_be_visible()
    step = page.get_by_role("listitem").and_(page.locator("[aria-current=step]"))
    expect(step.get_by_role("heading", name="Masukkan domain dan server Anda")).to_be_visible()
    page.get_by_role("link", name="Topologi", exact=True).click()
    expect(page.get_by_text("Belum ada subdomain.", exact=True)).to_be_visible()
    page.get_by_role("link", name="Buka daftar subdomain").click()
    page.get_by_role("button", name="Tambah", exact=True).first.click()
    page.get_by_placeholder("app.example.com").fill("qa.example.com")
    page.get_by_role("button", name="Simpan", exact=True).click()
    row = page.get_by_role("row", name=re.compile(r"qa\.example\.com"))
    expect(row.get_by_role("cell", name="Belum dipantau", exact=True)).to_be_visible()
    page.get_by_role("link", name="Beranda", exact=True).click()
    expect(step.get_by_role("heading", name="Pilih ke mana Layer8 mengabari")).to_be_visible()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--disposable-port", required=True, type=int)
    parser.add_argument("--cdp", help="Use an existing local Chrome instance instead of launching Chromium")
    args = parser.parse_args()
    with sync_playwright() as playwright:
        browser = (playwright.chromium.connect_over_cdp(args.cdp)
                   if args.cdp else playwright.chromium.launch())
        context = browser.new_context()
        try:
            first_run(context.new_page(), f"http://127.0.0.1:{args.disposable_port}")
        finally:
            context.close()
