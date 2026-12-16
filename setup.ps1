# Lizi one-time setup: models + local speech-to-text.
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
Step "Pulling nomic-embed-text (memory search, ~270 MB)"
ollama pull nomic-embed-text

# 2. whisper.cpp server ---------------------------------------------------
$whisper = Join-Path $PSScriptRoot "whisper"
New-Item -ItemType Directory -Force -Path $whisper | Out-Null

$gpu = [bool](Get-Command nvidia-smi -ErrorAction SilentlyContinue)
$haveServer = Get-ChildItem -Path $whisper -Recurse -Filter "whisper-server.exe" -ErrorAction SilentlyContinue
$haveCuda = Get-ChildItem -Path $whisper -Recurse -Filter "*cuda*.dll" -ErrorAction SilentlyContinue
# An NVIDIA GPU with a CPU-only whisper: move the CPU build aside and fetch the GPU one
# (transcribing on the GPU is several times faster).
$upgrade = $haveServer -and $gpu -and -not $haveCuda -and (Test-Path (Join-Path $whisper "Release"))
if ($upgrade) {
    Step "NVIDIA GPU found but whisper is the CPU build: getting the GPU build"
    $haveServer = $null
}
if ($haveServer) {
    Step "whisper-server already installed"
} else {
    Step "Finding a whisper.cpp release with Windows builds"
    # Recent releases don't always ship every Windows zip, so look back through several.
    $releases = Invoke-RestMethod -Uri "https://api.github.com/repos/ggml-org/whisper.cpp/releases?per_page=20" -Headers @{ "User-Agent" = "lizi-setup" }
    $releases = $releases | Where-Object { -not $_.draft }
    function Find-Asset($pattern) {
        foreach ($r in $releases) {
            $win = $r.assets | Where-Object { $_.name -match "x64" -and $_.name -match "\.zip$" -and $_.name -notmatch "Win32|xcframework|jar|linux|ubuntu|macos|android" }
            $a = $win | Where-Object { $_.name -match $pattern } | Select-Object -First 1
            if ($a) { return @($a, $r) }
        }
        return $null
    }
    $found = $null
    # With an NVIDIA GPU, search ALL recent releases for a CUDA build before settling for CPU.
    if ($gpu) { $found = Find-Asset "cublas-12|cuda-12" }
    if (-not $found) {
        if ($gpu) { Write-Host "  No CUDA build in recent releases, using the CPU build." }
        $found = Find-Asset "^whisper-bin-x64\.zip$"
    }
    if (-not $found) { $found = Find-Asset "blas-bin-x64" }
    if (-not $found) {
        throw "No Windows x64 build found in the last 20 whisper.cpp releases. Download one by hand from github.com/ggml-org/whisper.cpp/releases and unzip it into $whisper"
    }
    $asset, $rel = $found

    $zip = Join-Path $env:TEMP $asset.name
    Step "Downloading $($asset.name) ($([math]::Round($asset.size / 1MB)) MB) from $($rel.tag_name)"
    curl.exe -L --fail -o $zip $asset.browser_download_url
    if ($upgrade -and $asset.name -match "cublas|cuda") {
        # Downloaded fine: keep the CPU build as Release-cpu (Lizi ignores it) and unzip the GPU one.
        $bak = "Release-cpu"
        if (Test-Path (Join-Path $whisper $bak)) { $bak = "Release-cpu-" + (Get-Date -Format "yyyyMMddHHmmss") }
        Rename-Item (Join-Path $whisper "Release") $bak
    }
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
if (-not (Test-Path (Join-Path $PSScriptRoot "target\release\lizi.exe"))) {
    Step "Building Lizi (first build takes a few minutes)"
    cargo build --release
}

Step "Done"
Write-Host "Allow the microphone once: Settings > Privacy & security > Microphone > 'Let desktop apps access your microphone'."
Write-Host "Start Lizi with run.bat. Look for the cat icon in the tray (^)." -ForegroundColor Green
