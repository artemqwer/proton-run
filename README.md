# Proton Run

**Запускай Windows `.exe` та `.msi` у Linux через umu-launcher і Proton — без Steam і окремого лаунчера.**

Proton Run реєструє Windows-файли як системні програми, запускає їх у фоні та імпортує встановлені ярлики в меню застосунків Omarchy/Linux.

> Це обгортка над `umu-run`, Wine і Proton. Це не Wine-пісочниця й не власна сумісність із Windows-програмами.

## Можливості

- Відкриття `.exe` і `.msi` подвійним кліком
- Окремий постійний Wine-префікс для встановлених Windows-програм
- Фоновий запуск без термінального вікна
- Режим очікування з поверненням реального коду завершення
- Автоматична реєстрація MIME-асоціацій і `.desktop`-запису
- Імпорт `.lnk` із Windows Start Menu і Desktop у меню Linux
- Опціональне вилучення іконок через `wrestool` і `icotool`
- Вивід помилок у журнал і повідомлення через `notify-send`
- Локальний виджет Omarchy для перевірки backend і синхронізації ярликів
- Передача аргументів напряму, без shell
- Нуль сторонніх Rust crate-залежностей

## Швидкий старт

Потрібен Arch Linux або сумісний дистрибутив на основі Arch, наприклад CachyOS або Omarchy.

```sh
curl -fsSL https://raw.githubusercontent.com/artemqwer/proton-run/master/install.sh | bash
```

Запускай інсталятор звичайним користувачем, **не через `sudo`**.

Після встановлення відкрий довільний `.exe` або `.msi` у файловому менеджері. Якщо система показує вибір програми, обери **Proton Run**.

## Що встановлює інсталятор

На Omarchy скрипт:

1. перевіряє локальний плагін;
2. встановлює потрібні пакети через `omarchy pkg add`;
3. збирає Rust-бінарник у release-режимі;
4. встановлює MIME-асоціації EXE/MSI;
5. копіює плагін до `~/.config/omarchy/plugins/`;
6. додає віджет **Proton** праворуч на панелі.

На звичайному Arch або CachyOS інсталятор працює без Omarchy-плагіна: збирає ранер, встановлює пакети через `pacman` і реєструє desktop/MIME інтеграцію.

Стандартні пакети:

- `base-devel`
- `umu-launcher`
- `xdg-utils`
- `desktop-file-utils`
- `libnotify`
- `icoutils`
- `git`
- `rust`, якщо вже немає `cargo` і `rustc`

Інсталятор не встановлює GPU-драйвери і не вибирає їх за твою модель відеокарти. 32-бітні бібліотеки та Vulkan-підтримка мають бути налаштовані окремо.

## Локальне встановлення

Клонуй репозиторій і перевір план без зміни системи:

```sh
git clone https://github.com/artemqwer/proton-run.git
cd proton-run
./install.sh --dry-run
```

Справжнє встановлення:

```sh
./install.sh
```

Для автоматизації без інтерактивного підтвердження:

```sh
./install.sh --yes
```

Скрипт враховує `XDG_CONFIG_HOME` і `XDG_DATA_HOME`. Повторне встановлення оновлює бінарник і плагін. Попередній плагін зберігається в `~/.config/omarchy/plugin-backups/`. Якщо копіювання нового плагіна не вдається, попередня версія автоматично відновлюється.

## Збірка вручну

Варіант без інсталятора:

```sh
git clone https://github.com/artemqwer/proton-run.git
cd proton-run
cargo build --release
./target/release/proton-run doctor
```

Запуск EXE:

```sh
./target/release/proton-run run /absolute/path/app.exe
```

Запуск MSI:

```sh
./target/release/proton-run run /absolute/path/setup.msi
```

Команда `run` необов’язкова:

```sh
./target/release/proton-run /absolute/path/app.exe
```

Додаткові аргументи передаються без shell:

```sh
./target/release/proton-run wait /absolute/path/app.exe --some-option "value with spaces"
```

## Режими запуску

| Команда | Поведінка |
| --- | --- |
| `proton-run FILE.exe` | Запускає фоновий worker |
| `proton-run run FILE.exe` | Те саме, що без `run` |
| `proton-run wait FILE.exe` | Чекає процес і повертає його код завершення |
| `proton-run FILE.msi` | Запускає `msiexec /i Z:\...` у Wine |
| `proton-run doctor` | Перевіряє шлях до `umu-run` і префікса |
| `proton-run install-desktop` | Встановлює desktop-entry і MIME-асоціації |
| `proton-run sync-shortcuts` | Імпортує ярлики вручну |

Звичайний запуск повертає керування одразу після старту фонового worker-а. Він не чекає успішного завершення Windows-програми. Результат і вивід записуються у журнал.

Шляхи журналів:

- `${XDG_STATE_HOME:-~/.local/state}/proton-run/logs/`

Журнали поки не ротуються автоматично.

## Підключення подвійного кліка

Установи desktop-запис і файлові асоціації:

```sh
./target/release/proton-run install-desktop
```

Команда:

- копіює бінарник у `~/.local/share/proton-run/bin/proton-run`;
- створює `~/.local/share/applications/proton-run.desktop`;
- прив’язує Proton Run до MIME-типів EXE/MSI;
- створює `~/.local/bin/proton-run`, якщо каталог доступний для користувача.

Ця операція змінює поточні EXE/MSI-асоціації. Попередній обробник можна повернути через меню «Відкрити за допомогою…» у файловому менеджері.

Після оновлення ранера повтори `install-desktop`, щоб оновити встановлену копію і desktop-entry.

## Wine-префікс

Типовий префікс:

```text
~/.local/share/proton-run/prefixes/default
```

Або вираховується як:

```text
$XDG_DATA_HOME/proton-run/prefixes/default
```

Префікс спільний: встановлені EXE не губляться між запусками і не потребують повторної інсталяції.

Для окремої програми або набору несумісних програм використай власний префікс:

```sh
PROTON_RUN_PREFIX=/absolute/path/to/prefix proton-run /absolute/path/app.exe
```

Для встановлення й наступного запуску має використовуватися той самий шлях префікса. Не запускай кілька інсталяторів одночасно в одному префіксі.

## Автоматичні ярлики

Під час роботи backend ранер:

1. через 1 секунду перевіряє Windows Start Menu та Desktop;
2. повторює перевірку кожні 10 секунд;
3. синхронізує ярлики ще раз після завершення backend процесу.

Виявлені `.lnk` перетворюються на `.desktop`-записи в меню Linux. Назва взята з імені Windows-ярлика, включно з Unicode.

Ручна синхронізація:

```sh
proton-run sync-shortcuts
```

Генеровані записи мають імена `proton-run-app-*.desktop`. Видалення вихідного `.lnk` видаляє лише відповідний запис цього префікса.

Обмеження:

- оригінальна EXE/ICO-піктограма з’являється лише за наявності `wrestool` і `icotool`;
- назва береться з `.lnk`, а не з метаданих EXE;
- portable-програма без Windows-ярлика не створює пункт меню автоматично;
- символьні посилання не обходяться;
- постійної служби синхронізації немає;
- доступність окремих типів `.lnk` залежить від Wine.

## Віджет Omarchy

Кнопка **Proton** у панелі відкриває картку з двома діями:

- **Перевірити backend** — викликає `doctor`;
- **Синхронізувати ярлики** — викликає `sync-shortcuts`.

Віджет підтримує теми й переклади `uk` / `en`. Команди передаються масивом аргументів без shell, а діагностика обмежена 4096 символами і завжди рендериться як plain text.

Вимкнути віджет без видалення програми чи префікса:

```sh
omarchy plugin disable local.proton-run
```

Повторно ввімкнути:

```sh
omarchy plugin enable local.proton-run --section right
```

## Змінні середовища

| Змінна | Типове значення | Призначення |
| --- | --- | --- |
| `PROTON_RUN_UMU` | пошук у `PATH` | Абсолютний шлях до `umu-run` |
| `PROTON_RUN_PREFIX` | `~/.local/share/proton-run/prefixes/default` | Окремий Wine-префікс |
| `PROTON_RUN_GAME_FIXES` | вимкнено | `1` вмикає ігрові патчі GE-ProtonFixes |
| `PROTON_RUN_NO_SYNC` | вимкнено | `1` вимикає періодичну синхронізацію до завершення процесу |
| `PROTONPATH` | `GE-Proton` | Версія або шлях Proton, зрозумілий umu |
| `XDG_DATA_HOME` | `~/.local/share` | Дані, бінарники, префікси |
| `XDG_STATE_HOME` | `~/.local/state` | Журнали |
| `XDG_CONFIG_HOME` | `~/.config` | Конфігурація плагіна |

Для ігор із GE-ProtonFixes:

```sh
PROTON_RUN_GAME_FIXES=1 proton-run /absolute/path/game.exe
```

Для вимкнення синхронізації ярликів під час очікування:

```sh
PROTON_RUN_NO_SYNC=1 proton-run wait /absolute/path/app.exe
```

Змінні, задані лише в терміналі, не завжди доступні desktop-файлу або файловому менеджеру. Для постійних налаштувань використовуй налаштування середовища своєї графічної сесії.

## Діагностика

Перевірка backend і шляхів:

```sh
proton-run doctor
```

`doctor` перевіряє наявність `umu-run` і конфігурацію префікса, але не перевіряє сумісність конкретної Windows-програми.

Журнали запуску:

```sh
ls -lt "${XDG_STATE_HOME:-$HOME/.local/state}/proton-run/logs"
```

За потреби запусти без фонової від'єднаності:

```sh
proton-run wait /absolute/path/app.exe
```

## Безпека й обмеження

- Wine/Proton не є пісочницею. Windows-програма може читати й змінювати доступні користувачу файли.
- Запускай лише EXE/MSI та інсталятори, яких тобі довіряєш.
- Не всі Windows-програми сумісні. DRM, античити, ядрові драйвери, специфічні служби та деякі модулі можуть не працювати.
- MSI-шляхи мають бути валідними UTF-8. Для MSI використовується Wine-відображення `Z:` на `/`.
- Proton і umu можуть завантажувати GE-Proton та runtime під час першого запуску. Потрібні інтернет і вільне місце на диску.
- `UMU_ZENITY` прибирається ранером, а `PROTONFIXES_DISABLE=1` вмикається за замовчуванням. Це не приховує власні діалоги Windows-програми чи Wine.
- Інсталятор не завантажує довільні EXE/MSI та не виконує завантажені shell-скрипти.

## Видалення

Видалення зв'язків із поточним користувачем:

```sh
rm -f ~/.local/share/applications/proton-run.desktop
rm -f ~/.local/bin/proton-run
rm -rf ~/.local/share/proton-run/bin
```

Щоб видалити префікс і встановлені Windows-програми, видали окремо:

```sh
rm -rf ~/.local/share/proton-run/prefixes
```

Для видалення Omarchy-плагіна:

```sh
omarchy plugin disable local.proton-run
rm -rf ~/.config/omarchy/plugins/local.proton-run
```

## Розробка й перевірки

```sh
cargo fmt --check
cargo test
cargo clippy --all-targets -- -D warnings
cargo build --release
bash -n install.sh
python3 -m unittest discover -s tests -p 'test_*.py'
python3 tests/smoke.py
```

Для повного smoke-тесту release-бінарник створюється в `target/release/`. Тести не звертаються до реального umu, мережі або системних MIME-асоціацій.

Для перевірки плагіна в Omarchy:

```sh
omarchy plugin validate omarchy-plugin
omarchy agent look plugin omarchy-plugin
```
