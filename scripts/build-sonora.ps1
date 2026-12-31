$ErrorActionPreference = "Stop"

try {
    [Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false)
    [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
} catch {
    # Ignore console encoding errors in redirected hosts
}

$ProjectRoot = Split-Path -Parent $PSScriptRoot
$Desktop = [Environment]::GetFolderPath("Desktop")
$CargoBin = Join-Path $env:USERPROFILE ".cargo\bin"

if ((Test-Path $CargoBin) -and ($env:PATH -notlike "*$CargoBin*")) {
    $env:PATH = "$CargoBin;$env:PATH"
}

function Stop-SonoraIfRunning {
    $procs = Get-Process -Name "sonora" -ErrorAction SilentlyContinue
    if ($procs) {
        Write-Host "Найден запущенный процесс sonora — останавливаю..." -ForegroundColor Yellow
        $procs | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 300
    }
}

function Format-FileSizeMiB {
    param([string]$Path)
    $bytes = (Get-Item -LiteralPath $Path).Length
    return "{0:N2} MiB ({1:N0} байт)" -f ($bytes / 1MB), $bytes
}

function Offer-OpenFolder {
    param([string]$FilePath)
    $answer = Read-Host "Открыть папку с файлом в Проводнике? (y/n)"
    if ($answer -match "^(y|yes|д|да)$") {
        Start-Process -FilePath "explorer.exe" -ArgumentList "/select,`"$FilePath`""
    }
}

function Pause-BeforeExit {
    Write-Host ""
    [void](Read-Host "Нажмите Enter для выхода")
}

Write-Host "========================================" -ForegroundColor DarkGray
Write-Host "  Sonora — Сборка и проверка" -ForegroundColor White
Write-Host "========================================" -ForegroundColor DarkGray
Write-Host "Проект: $ProjectRoot" -ForegroundColor Gray
Write-Host ""

if (-not (Get-Command npm -ErrorAction SilentlyContinue)) {
    Write-Host "Ошибка: npm не найден в PATH. Установите Node.js." -ForegroundColor Red
    Pause-BeforeExit
    exit 1
}
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "Ошибка: cargo не найден в PATH. Проверьте $CargoBin." -ForegroundColor Red
    Pause-BeforeExit
    exit 1
}

Write-Host "Выберите действие:" -ForegroundColor White
Write-Host "  1 — Собрать только sonora.exe"
Write-Host "  2 — Собрать установщик NSIS и скопировать на Рабочий стол"
Write-Host "  3 — Запустить проверку и тесты (npm run build + cargo test)"
Write-Host "  0 — Выход"
Write-Host ""

$choice = (Read-Host "Введите номер (0-3)").Trim()
if ($choice -eq "0" -or [string]::IsNullOrEmpty($choice)) {
    Write-Host "Выход." -ForegroundColor Gray
    exit 0
}

Set-Location -LiteralPath $ProjectRoot
$stopwatch = [System.Diagnostics.Stopwatch]::StartNew()
$resultFile = $null
$exitCode = 0

try {
    switch ($choice) {
        "1" {
            Stop-SonoraIfRunning
            Write-Host "`nСборка релизного sonora.exe..." -ForegroundColor Cyan
            & npx tauri build --no-bundle
            if ($LASTEXITCODE -ne 0) { throw "Сборка завершилась с кодом $LASTEXITCODE" }

            $exePath = Join-Path $ProjectRoot "src-tauri\target\release\sonora.exe"
            if (-not (Test-Path -LiteralPath $exePath)) { throw "Файл не найден: $exePath" }

            $resultFile = $exePath
            Write-Host "`nГотово за $($stopwatch.Elapsed.ToString('mm\:ss'))" -ForegroundColor Green
            Write-Host "Файл:   $exePath" -ForegroundColor White
            Write-Host "Размер: $(Format-FileSizeMiB $exePath)" -ForegroundColor Gray
        }
        "2" {
            Stop-SonoraIfRunning
            Write-Host "`nСборка NSIS-установщика..." -ForegroundColor Cyan
            & npx tauri build --bundles nsis
            if ($LASTEXITCODE -ne 0) { throw "Сборка установщика завершилась с кодом $LASTEXITCODE" }

            $nsisDir = Join-Path $ProjectRoot "src-tauri\target\release\bundle\nsis"
            $setup = Get-ChildItem -LiteralPath $nsisDir -Filter "*-setup.exe" -File |
                Sort-Object LastWriteTime -Descending |
                Select-Object -First 1
            if (-not $setup) { throw "Установщик *-setup.exe не найден в $nsisDir" }

            $desktopSetup = Join-Path $Desktop "Sonora-Setup.exe"
            Copy-Item -LiteralPath $setup.FullName -Destination $desktopSetup -Force

            $resultFile = $desktopSetup
            Write-Host "`nГотово за $($stopwatch.Elapsed.ToString('mm\:ss'))" -ForegroundColor Green
            Write-Host "Сборка:       $($setup.FullName)" -ForegroundColor White
            Write-Host "Рабочий стол: $desktopSetup" -ForegroundColor White
            Write-Host "Размер:       $(Format-FileSizeMiB $desktopSetup)" -ForegroundColor Gray
        }
        "3" {
            Write-Host "`n[1/2] Проверка фронтенда (npm run build)..." -ForegroundColor Cyan
            & npm run build
            if ($LASTEXITCODE -ne 0) { throw "npm run build завершился с кодом $LASTEXITCODE" }

            Write-Host "`n[2/2] Тесты Rust-бэкенда (cargo test)..." -ForegroundColor Cyan
            & cargo test --manifest-path (Join-Path $ProjectRoot "src-tauri\Cargo.toml")
            if ($LASTEXITCODE -ne 0) { throw "cargo test завершился с кодом $LASTEXITCODE" }

            Write-Host "`nВсе проверки и тесты пройдены за $($stopwatch.Elapsed.ToString('mm\:ss'))" -ForegroundColor Green
        }
        default {
            Write-Host "Неизвестный выбор: $choice" -ForegroundColor Yellow
            $exitCode = 1
        }
    }
} catch {
    Write-Host "`nОШИБКА: $($_.Exception.Message)" -ForegroundColor Red
    $exitCode = 1
}

if ($resultFile -and $exitCode -eq 0) {
    Write-Host ""
    Offer-OpenFolder -FilePath $resultFile
}

Pause-BeforeExit
exit $exitCode
