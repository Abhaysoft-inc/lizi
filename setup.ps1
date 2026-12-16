# Drishti one-time setup: models + local speech-to-text.
# Run from this folder:  powershell -ExecutionPolicy Bypass -File setup.ps1
# (or just double-click setup.bat)

$ErrorActionPreference = "Stop"
$ProgressPreference = "SilentlyContinue"
Set-Location -Path $PSScriptRoot

function Step($msg) { Write-Host "`n==> $msg" -ForegroundColor Cyan }

# 1. Ollama models -------------------------------------------------------
Step "Checking Ollama"
if (-not (Get-Command ollama -ErrorAction SilentlyContinue)) {
    Write-Host "Ollama not found. Install it from https://ollama.com and run this again." -ForegroundColor Red
    exit 1
}
Step "Pulling qwen3:1.7b (main model, ~1.4 GB)"
ollama pull qwen3:1.7b
Step "Pulling qwen3-vl:4b-instruct (vision fallback, ~3.3 GB)"
ollama pull qwen3-vl:4b-instruct

# 2. whisper.cpp server ---------------------------------------------------
$whisper = Join-Path $PSScriptRoot "whisper"
New-Item -ItemType Directory -Force -Path $whisper | Out-Null

$haveServer = Get-ChildItem -Path $whisper -Recurse -Filter "whisper-server.exe" -ErrorAction SilentlyContinue
if ($haveServer) {
    Step "whisper-server already installed"
} else {
    Step "Finding the latest whisper.cpp release"
    $rel = Invoke-RestMethod -Uri "https://api.github.com/repos/ggml-org/whisper.cpp/releases/latest" -Headers @{ "User-Agent" = "drishti-setup" }
    $gpu = [bool](Get-Command nvidia-smi -ErrorAction SilentlyContinue)
    $asset = $null
    if ($gpu) { $asset = $rel.assets | Where-Object { $_.name -like "whisper-cublas-12*-bin-x64.zip" } | Select-Object -First 1 }
    if (-not $asset) { $asset = $rel.assets | Where-Object { $_.name -eq "whisper-bin-x64.zip" } | Select-Object -First 1 }
    if (-not $asset) { throw "Could not find a Windows x64 build in release $($rel.tag_name)" }

    $zip = Join-Path $env:TEMP $asset.name
    Step "Downloading $($asset.name) ($([math]::Round($asset.size / 1MB)) MB) from $($rel.tag_name)"
    curl.exe -L --fail -o $zip $asset.browser_download_url
    Step "Unzipping into $whisper"
    Expand-Archive -Path $zip -DestinationPath $whisper -Force
    Remove-Item $zip
}

# 3. Whisper model ----------------------------------------------------------
$model = Join-Path $whisper "ggml-small-q5_1.bin"
if (Test-Path $model) {
    Step "Whisper model already downloaded"
} else {
    Step "Downloading Whisper model ggml-small-q5_1.bin (~190 MB, English + Hindi)"
    curl.exe -L --fail -o $model "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin"
}

# 4. Build ------------------------------------------------------------------
if (-not (Test-Path (Join-Path $PSScriptRoot "target\release\drishti.exe"))) {
    Step "Building Drishti (first build takes a few minutes)"
    cargo build --release
}

Step "Done"
Write-Host "Allow the microphone once: Settings > Privacy & security > Microphone > 'Let desktop apps access your microphone'."
Write-Host "Start Drishti with run.bat. Look for the eye icon in the tray (^)." -ForegroundColor Green
