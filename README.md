# Voxlite

[English](#english) | [فارسی](#fa)

<a id="english"></a>

## English

A lightweight local offline speech-to-text API engine with offline
translation for Windows and Linux, using [TinyASR](https://github.com/dkaraush/tinyasr) and [TinyTranslate](https://github.com/dkaraush/tinytranslate).
Dictation apps such as VocaLinux connect to it and get text back,
fully offline — dictate in Persian and get English typed, if you
want. Persian works out of the box
with the [Shenava Rizeh 1.6](https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.6)
model on the [tinyasr](https://github.com/dkaraush/tinyasr) engine,
and you can add models for other languages yourself.

It is a single executable: the model is embedded in the program, no
Python, ffmpeg or container needed. It runs on Linux and Windows,
both on the desktop for dictation with apps such as VocaLinux and on
a server.

The user interface (settings page and tray menu) is available in
Persian and English; Persian is the default and you can switch it at
the top of the settings page. Want another UI language? See
[CONTRIBUTING.md](CONTRIBUTING.md).

**Features**

- Persian built in, fast on CPU, fully offline; your voice never
  leaves the computer
- **Offline, on-device translation**: dictate in Persian and get
  English text typed, fully on your own computer; the translation
  model (tinytranslate) is downloaded once when you enable it, and
  after that everything works offline
- Add any compatible language model yourself, including
  multi-language models such as `en-fa`
- OpenAI-compatible API, works with VocaLinux, OpenWhispr,
  TapWisper and similar dictation apps
- Tray icon, app launcher icon and a settings page in the browser,
  with a microphone dictation test and a built-in help section
- Starts automatically at login on desktop, at boot on a headless
  server; single instance, capped rotating log
- Settings save safely: a busy port is rejected before saving, and
  the last working configuration is restored automatically if a
  restart fails

> Note: this server has no authentication. By default it listens
> only on `127.0.0.1`. If you run it on a server, put your own
> protective layer or reverse proxy in front of it.

### Install

From this repository's Releases page:

- **Windows:** run the `...-windows-x86_64-setup.exe` file (for old
  32-bit Windows, the `...-windows-x86-setup.exe` build). It installs
  without admin rights and starts in the background when you sign in
  to Windows. If SmartScreen warns: "More info", then "Run anyway".
- **Linux (Ubuntu/Pop!_OS and the Debian family):** install the
  `.deb` file:

  ```bash
  sudo apt install ./voxlite_*_amd64.deb
  ```

  It starts automatically when you log in (a systemd user service).
  On a headless server the installer detects that and enables the
  system service instead, so it runs from boot; its config is
  `/etc/voxlite/config.toml` and its log is
  `/var/lib/voxlite/voxlite.log`.
- **Fedora/RHEL/openSUSE:** install the `.rpm` file:

  ```bash
  sudo dnf install ./voxlite_*_x86_64.rpm
  ```

  Same desktop/headless detection as the `.deb`.
- **Other Linux distributions:** unpack the tarball and run
  `install.sh`; it is a per-user install and needs no admin rights.

### Running

The server comes up at `http://127.0.0.1:8767`. In your dictation
app's settings, use that as the server address and `voxlite-fa` as
the model name.

### API

- `GET /` health check
- `GET /v1/models` model list
- `POST /v1/audio/transcriptions` a WAV file as multipart; optional
  fields: `language` (any installed language, e.g. `fa`, `fa-IR`,
  `en`), `prompt` for special words, and
  `response_format` with `json`, `text` or `verbose_json`

Input is WAV only, but any WAV is accepted: any sample rate, mono or
stereo, 16/24/32-bit or float; conversion to 16 kHz mono happens
inside the program.

### Tray icon and graphical settings

On the desktop, Voxlite has a tray icon and an app launcher icon
(it starts by itself when you log in). Either opens the settings
page in your browser: `http://127.0.0.1:8767/settings`

The settings page only opens from this computer itself. Saving
restarts Voxlite automatically and the page comes back by itself.
The settings page also has a microphone dictation test, a help
section explaining how to connect dictation apps (VocaLinux,
OpenWhispr, TapWisper and any OpenAI-compatible app), and the UI
language switch (Persian/English).

### Adding another language

Persian is built into the program. For another language, download
that language's model file from the
[tinyasr repository](https://github.com/dkaraush/tinyasr) (it has
ready models for 75 languages) or any compatible model you find,
then in the settings page, under "Languages", specify the model's
language and choose the file. The program validates and installs
the model. In your dictation app, set the language with the
`language` field, e.g. `en` for English.

Multi-language models work too: specify all their languages, joined
with hyphens exactly as in the model file name, e.g. `en-fa` or
`ta-te-kn-ml`. The model then serves each of its languages.

### Text configuration

The config file:

- Linux: `~/.config/voxlite/config.toml`
- Windows: `%APPDATA%\voxlite\config.toml`

```toml
host = "127.0.0.1"
port = 8767
log_level = "info"   # info | debug | off
threads = 4
beam = 4
prompt = ""
default_language = "fa"
ui_language = "fa"   # fa | en
```

All of these can also be changed with command-line options; see
`--help`. Log level `off` means no log is written. The log file has
a size cap and rotates by itself.

If one instance of the program is already running, a second instance
notices and exits.

### Building from source

You need Rust:

```bash
bash scripts/fetch-models.sh
cargo build --release
```

The models are embedded into the executable at build time.

### License

This project's code is MIT. The Shenava Rizeh model is
GPL-3.0-or-later and the tinyasr library is Apache 2.0; details in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

---

<a id="fa"></a>

## فارسی

موتور سبک و محلی تبدیل گفتار به متن به صورت آفلاین، با ترجمه‌ی
آفلاین، برای ویندوز و لینوکس، با استفاده از
[TinyASR](https://github.com/dkaraush/tinyasr) و
[TinyTranslate](https://github.com/dkaraush/tinytranslate). برنامه‌های دیکته مثل VocaLinux به آن وصل می‌شوند و
متن تحویل می‌گیرند، کاملاً آفلاین؛ اگر بخواهید فارسی دیکته کنید و
انگلیسی تحویل بگیرید. فارسی از همان اول آماده است، با مدل
[شنوا ریزه ۱٫۶](https://huggingface.co/Reza2kn/Shenava-Rizeh-v1.6)
روی موتور [tinyasr](https://github.com/dkaraush/tinyasr)، و مدل
زبان‌های دیگر را خودتان می‌توانید اضافه کنید.

یک فایل اجرایی واحد است: مدل داخل خود برنامه است، پایتون و ffmpeg و
کانتینر لازم نیست. روی لینوکس و ویندوز اجرا می‌شود، هم روی دسکتاپ برای
دیکته با برنامه‌هایی مثل VocaLinux، هم روی سرور.

رابط کاربری برنامه (صفحه‌ی تنظیمات و منوی سینی) به فارسی و انگلیسی
است؛ پیش‌فرض فارسی است و از بالای صفحه‌ی تنظیمات می‌توانید عوضش
کنید. زبان دیگری برای رابط می‌خواهید؟
[CONTRIBUTING.md](CONTRIBUTING.md) را ببینید.

**ویژگی‌ها**

- فارسی داخل برنامه، سریع روی پردازنده و کاملاً آفلاین؛ صدای شما
  از کامپیوتر بیرون نمی‌رود
- **ترجمه‌ی آفلاین روی خود دستگاه**: فارسی دیکته کنید و متن انگلیسی
  تحویل بگیرید، کاملاً روی کامپیوتر خودتان؛ مدل ترجمه
  (tinytranslate) موقع فعال کردن یک بار دانلود می‌شود و بعد از آن
  همه‌چیز آفلاین کار می‌کند
- هر مدل زبان سازگاری را خودتان اضافه کنید، از جمله مدل‌های
  چندزبانه مثل `en-fa`
- API سازگار با OpenAI؛ با VocaLinux و OpenWhispr و TapWisper و
  برنامه‌های دیکته‌ی مشابه کار می‌کند
- آیکن سینی، آیکن در لیست برنامه‌ها و صفحه‌ی تنظیمات در مرورگر،
  با تست دیکته با میکروفون و بخش راهنمای داخلی
- روی دسکتاپ موقع ورود و روی سرور بدون محیط گرافیکی از لحظه‌ی بوت
  خودش اجرا می‌شود؛ تک‌نمونه است و لاگش سقف حجم دارد و می‌چرخد
- ذخیره‌ی تنظیمات امن است: پورت اشغال قبل از ذخیره رد می‌شود و اگر
  راه‌اندازی مجدد خراب شود، آخرین تنظیمات سالم خودکار برمی‌گردد

> توجه: این سرور احراز هویت ندارد. پیش‌فرض فقط روی `127.0.0.1` گوش
> می‌دهد. اگر روی سرور اجراش می‌کنید، خودتان جلویش لایه‌ی محافظتی یا
> ریورس‌پروکسی بگذارید.

### نصب

از صفحه‌ی Releases همین مخزن:

- **ویندوز:** فایل `...-windows-x86_64-setup.exe` را اجرا کنید (برای ویندوزهای قدیمی ۳۲ بیتی، نسخه‌ی `...-windows-x86-setup.exe`). بدون
  نیاز به دسترسی ادمین نصب می‌شود و موقع ورود به ویندوز خودش در
  پس‌زمینه اجرا می‌شود. اگر SmartScreen هشدار داد:
  ‏«More info» و بعد «Run anyway».
- **لینوکس (اوبونتو/Pop!_OS و خانواده‌ی دبیان):** فایل `.deb` را نصب
  کنید:

  ```bash
  sudo apt install ./voxlite_*_amd64.deb
  ```

  موقع ورود به سیستم خودش اجرا می‌شود (سرویس systemd کاربری).
  روی سرور بدون محیط گرافیکی، نصاب خودش تشخیص می‌دهد و به‌جای آن
  سرویس سیستمی را فعال می‌کند تا از لحظه‌ی بوت اجرا شود؛ کانفیگش
  `/etc/voxlite/config.toml` و لاگش `/var/lib/voxlite/voxlite.log`
  است.
- **فدورا/RHEL/اوپن‌سوزه:** فایل `.rpm` را نصب کنید:

  ```bash
  sudo dnf install ./voxlite_*_x86_64.rpm
  ```

  تشخیص دسکتاپ و سرور مثل بسته‌ی deb است.
- **بقیه‌ی توزیع‌های لینوکس:** tarball را باز کنید و `install.sh` را
  اجرا کنید؛ نصب کاربری است و ادمین نمی‌خواهد.

### اجرا

سرور روی `http://127.0.0.1:8767` بالا می‌آید. در تنظیمات برنامه‌ی
دیکته، آدرس سرور را همین و نام مدل را `voxlite-fa` بگذارید.

### API

- `GET /` بررسی سلامت
- `GET /v1/models` فهرست مدل
- `POST /v1/audio/transcriptions` فایل WAV به صورت multipart؛
  فیلدهای اختیاری: `language` ‏(هر زبان نصب‌شده، مثلاً fa یا fa-IR
  یا en)، ‏`prompt` برای کلمات
  خاص، و `response_format` با مقدارهای `json`، ‏`text` یا
  `verbose_json`

ورودی فقط WAV است، ولی هر نوع WAVی پذیرفته می‌شود: هر سمپل‌ریت، مونو
یا استریو، ۱۶/۲۴/۳۲ بیت یا فلوت؛ تبدیل به ۱۶ کیلوهرتز مونو داخل
برنامه انجام می‌شود.

### آیکن سینی و تنظیمات گرافیکی

روی دسکتاپ، Voxlite آیکن سینی و آیکن در لیست برنامه‌ها دارد (موقع
ورود به سیستم خودش اجرا می‌شود). هر کدام صفحه‌ی تنظیمات را در
مرورگر باز می‌کند: `http://127.0.0.1:8767/settings`

صفحه‌ی تنظیمات فقط از خود همین کامپیوتر باز می‌شود. با ذخیره کردن،
Voxlite خودش راه‌اندازی مجدد می‌شود و صفحه خودش برمی‌گردد. صفحه‌ی
تنظیمات تست دیکته با میکروفون، بخش راهنمای اتصال برنامه‌های دیکته
(VocaLinux و OpenWhispr و TapWisper و هر برنامه‌ی سازگار با OpenAI)
و انتخاب زبان رابط کاربری (فارسی/انگلیسی) را هم دارد.

### افزودن زبان دیگر

فارسی داخل برنامه است. برای زبان دیگر، فایل مدل آن زبان را از
[مخزن tinyasr](https://github.com/dkaraush/tinyasr) دانلود کنید
(مدل آماده‌ی ۷۵ زبان دارد) یا هر مدل سازگار دیگری که پیدا کردید،
بعد در صفحه‌ی تنظیمات، بخش «زبان‌ها»، زبان مدل را مشخص کنید و فایل
را انتخاب کنید. برنامه مدل را بررسی و نصب می‌کند. در برنامه‌ی دیکته
زبان را با فیلد `language` مشخص کنید، مثلاً `en` برای انگلیسی.

مدل‌های چندزبانه هم کار می‌کنند: همه‌ی زبان‌هایشان را با خط تیره
جدا کنید، دقیقاً همان‌طور که در اسم فایل مدل است، مثلاً `en-fa` یا
`ta-te-kn-ml`. مدل هر کدام از زبان‌هایش را سرویس می‌دهد.

### تنظیمات متنی

فایل تنظیمات:

- لینوکس: `~/.config/voxlite/config.toml`
- ویندوز: `%APPDATA%\voxlite\config.toml`

```toml
host = "127.0.0.1"
port = 8767
log_level = "info"   # info | debug | off
threads = 4
beam = 4
prompt = ""
default_language = "fa"
ui_language = "fa"   # fa | en
```

همه‌ی این‌ها با گزینه‌های خط فرمان هم قابل تغییرند؛ `--help` را ببینید.
سطح لاگ `off` یعنی هیچ لاگی نوشته نمی‌شود. لاگ فایل سقف حجم دارد و
خودش می‌چرخد.

اگر یک نمونه از برنامه در حال اجرا باشد، نمونه‌ی دوم خودش متوجه
می‌شود و بسته می‌شود.

### ساخت از سورس

به Rust نیاز دارید:

```bash
bash scripts/fetch-models.sh
cargo build --release
```

مدل‌ها موقع ساخت داخل فایل اجرایی قرار می‌گیرند.

### لایسنس

کد این پروژه MIT است. مدل شنوا ریزه GPL-3.0-or-later و کتابخانه‌ی
tinyasr آپاچی ۲٫۰ است؛ جزئیات در
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
