<#
.SYNOPSIS
Release-only Windows acceptance soak. Private isolation unless -Interactive.
.EXAMPLE
powershell -NoProfile -File scripts/soak_windows.ps1 -Minutes 120 -Constrained
.EXAMPLE
# Only after the user authorizes exclusive screen and clipboard use:
powershell -NoProfile -File scripts/soak_windows.ps1 -Minutes 120 -Constrained -Interactive
.NOTES
By default the child runs on a private window station/desktop; failure never
falls back automatically. -Interactive explicitly uses the current desktop and
shared clipboard, may take focus, and requires exclusive PC use for the entire
run. It overwrites previous clipboard data without reading or saving it. The
ownership guard stops on unexpected foreign clipboard ownership; profiles stay
local and must never be uploaded. This mode requires prior user authorization.
The owned EDIT acknowledgement retries only an empty destination with the same
exact synthetic clipboard generation, for at most one second/eight attempts.
Every attempt and busy acquisition is logged. Nonempty mismatches or changed
clipboard owner/generation fail immediately; the 100 ms dispatch gate remains.
Secondary HTML/RTF/DIB reads retry only busy clipboard acquisition for one second
on that same acknowledged owner/generation; missing or wrong acquired data fails.
The simulated constrained
profile uses one logical CPU, below-normal priority and a 512 MiB process job
memory ceiling; this does not establish performance on physical low-end PCs.
Constrained mode requires at least two initially available logical CPUs. It
reserves the lowest available bit for both app launches and pins the whole
observer/driver process to the other bits. Actual masks/priority/job limits and
missed-probe diagnostics are recorded; neither 100 ms budget is relaxed.
Create OUTPUT/cancel to cancel gracefully. Never reuse the profile/output path.
An existing ClipCat singleton makes startup fail safely; no other app is stopped.
Physical foreground paste/focus and accessibility require separate E2E evidence.
If local execution policy blocks this wrapper, invoke the compiled Rust harness
directly; do not change execution policy. Its arguments are BINARY OUTPUT SECONDS
WARMUP_SECONDS normal|constrained [interactive]. If default private station
creation is denied, stop; never silently switch modes. An ordinary separate
desktop still shares the clipboard. A dedicated Windows user session or disposable
Windows VM preserves isolation; -Interactive requires separate exclusive-PC approval.
#>
[CmdletBinding()]
param(
    [ValidateRange(0.05,1440)][double]$Minutes = 120,
    [switch]$Constrained,
    [switch]$Interactive,
    [string]$Binary,
    [string]$Output,
    [ValidateRange(0,86400)][int]$WarmupSeconds = 600,
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
if (-not $Binary) { $Binary = Join-Path $repo 'target/release/clipcat.exe' }
if (-not $Output) { $Output = Join-Path $repo ('target/validation/final-hardening/soak-' + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
$Binary = [IO.Path]::GetFullPath($Binary)
$Output = [IO.Path]::GetFullPath($Output)
if (Test-Path -LiteralPath $Output) { throw "Output already exists; choose a fresh synthetic output directory: $Output" }
Push-Location $repo
try {
    if (-not $SkipBuild) {
        $cargo = Join-Path $env:USERPROFILE '.cargo/bin/cargo.exe'
        & $cargo build --locked --release --bin clipcat --example windows_soak
        if ($LASTEXITCODE -ne 0) { throw 'Release harness build failed.' }
    }
    if (-not (Test-Path -LiteralPath $Binary -PathType Leaf)) { throw "Missing release binary: $Binary" }
    $harness = Join-Path $repo 'target/release/examples/windows_soak.exe'
    if (-not (Test-Path -LiteralPath $harness -PathType Leaf)) { throw "Missing harness: $harness" }
    $mode = if ($Constrained) { 'constrained' } else { 'normal' }
    New-Item -ItemType Directory -Path $Output | Out-Null
    $revision = (& git rev-parse HEAD).Trim()
    [ordered]@{
        revision = $revision
        binary = $Binary
        binary_sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $Binary).Hash
        harness_sha256 = (Get-FileHash -Algorithm SHA256 -LiteralPath $harness).Hash
        logical_processors = [Environment]::ProcessorCount
        requested_minutes = $Minutes
        constrained = [bool]$Constrained
        isolation = if ($Interactive) { 'foreground_shared_clipboard' } else { 'private_station_private_clipboard' }
        interactive_explicit_opt_in = [bool]$Interactive
        screen_and_clipboard_exclusive_required = [bool]$Interactive
        profile_local_only = $true
        started_utc = [DateTime]::UtcNow.ToString('o')
    } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Output 'run-input.json') -Encoding UTF8
    Write-Host "Starting $Minutes minute $mode soak. Evidence: $Output"
    $nativeArgs = @($Binary, $Output, ([int][Math]::Ceiling($Minutes * 60)), $WarmupSeconds, $mode)
    if ($Interactive) {
        Write-Warning 'INTERACTIVE SOAK: The test uses foreground windows and overwrites the shared clipboard. Keep this PC exclusive for the whole run. Previous clipboard data is neither read nor saved. Profiles must remain local.'
        $nativeArgs += 'interactive'
    }
    & $harness @nativeArgs
    if ($LASTEXITCODE -ne 0) { throw "Soak failed or incomplete; inspect $Output/summary.json and logs." }
} finally { Pop-Location }
