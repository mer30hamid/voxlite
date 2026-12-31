# Contributing to Voxlite

Thanks for helping! The easiest way to contribute is translating the
user interface into your language. No Rust knowledge needed for most
of it.

> **فارسی:** برای افزودن ترجمه‌ی رابط کاربری، فایل `locales/en.json`
> را کپی کنید، مقدارها را ترجمه کنید و زبان را در `src/i18n.rs`
> ثبت کنید؛ جزئیات در ادامه‌ی همین فایل (انگلیسی) آمده است.

## Adding a UI translation

All user-visible text (settings page, tray menu, notices) lives in
JSON files under `locales/`, one file per language: `fa.json`
(Persian, the default) and `en.json` (English). The files are
embedded into the executable at build time, so no extra files ship
next to the program.

1. Copy `locales/en.json` to `locales/<code>.json`, where `<code>`
   is your language's ISO 639-1 code (e.g. `ar.json` for Arabic,
   `tr.json` for Turkish, `de.json` for German).
2. Translate the **values** only. Keep every **key** exactly as it
   is, and keep placeholders like `{port}` in place — the program
   fills them in.
3. You do not have to finish everything at once: any missing key
   falls back to Persian, so a partial translation still works and
   can be completed later.
4. Register the language in `src/i18n.rs`: add one entry to the
   `LANGUAGES` list with the language code, its native name (as it
   should appear in the settings page), and whether it is
   right-to-left. This is the only code change needed.
5. Build and test: run Voxlite, open
   `http://127.0.0.1:8767/settings`, switch the UI language to
   yours, and check the whole page — layout direction (RTL/LTR),
   the dictation test, the languages section, the help section and
   the tray menu.
6. Open a pull request with the new `locales/<code>.json` file and
   the one-line `src/i18n.rs` change.

Notes:

- The UI language is separate from the speech model languages: a
  user can have an English interface and dictate in Persian.
- Log messages and technical errors stay in English on purpose, for
  easier debugging and searching; only user-visible text is
  translated.
- Keep the tone simple and friendly, as if explaining to a complete
  beginner. Short sentences beat formal ones.

## Other contributions

Bug reports and fixes are welcome too. For code changes, please keep
the program's spirit: one small executable, no new heavy
dependencies, works the same on Linux and Windows, and usable on a
headless server.
