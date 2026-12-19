param(
    [switch]$Uninstall
)

$ErrorActionPreference = 'Stop'

$configDir = Join-Path $env:USERPROFILE '.gemini\config'
$binDir    = Join-Path $configDir 'bin'
$binTarget = Join-Path $binDir 'antigravity-notify.exe'
$hooksPath = Join-Path $configDir 'hooks.json'

if ($Uninstall) {
    if (Test-Path $binTarget) {
        Remove-Item -LiteralPath $binTarget -Force
        Write-Host "Removed $binTarget"
    }
    if (Test-Path $hooksPath) {
        $raw = Get-Content -LiteralPath $hooksPath -Raw -Encoding UTF8
        if (-not [string]::IsNullOrWhiteSpace($raw)) {
            $json = $raw | ConvertFrom-Json
            if ($json.PSObject.Properties.Name -contains 'windows-notify') {
                $json.PSObject.Properties.Remove('windows-notify')
                $json | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $hooksPath -Encoding UTF8
                Write-Host "Removed 'windows-notify' hook from $hooksPath"
            }
        }
    }
    Write-Host "Uninstalled antigravity-notify."
    exit 0
}

# Locate or build the release executable
$prebuiltLocal = Join-Path $PSScriptRoot 'antigravity-notify.exe'
$cargoRelease  = Join-Path $PSScriptRoot 'target\release\antigravity-notify.exe'

if (Test-Path $prebuiltLocal) {
    $sourceExe = $prebuiltLocal
} else {
    if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
        throw "Rust/Cargo is required to build from source (https://rustup.rs), or place a prebuilt antigravity-notify.exe next to install.ps1."
    }
    Write-Host "Building antigravity-notify (release)..."
    Push-Location $PSScriptRoot
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
    $sourceExe = $cargoRelease
}

New-Item -Path $binDir -ItemType Directory -Force | Out-Null
Copy-Item -LiteralPath $sourceExe -Destination $binTarget -Force
Write-Host "Installed binary to $binTarget"

# Merge hook entry cleanly into ~/.gemini/config/hooks.json
New-Item -Path $configDir -ItemType Directory -Force | Out-Null
$hooksObj = $null
if (Test-Path $hooksPath) {
    $existing = Get-Content -LiteralPath $hooksPath -Raw -Encoding UTF8
    if (-not [string]::IsNullOrWhiteSpace($existing)) {
        $hooksObj = $existing | ConvertFrom-Json
    }
}
if ($null -eq $hooksObj) {
    $hooksObj = [PSCustomObject]@{}
}

$hookEntry = [PSCustomObject]@{
    PreToolUse = @(
        [PSCustomObject]@{
            matcher = 'ask_.*question|notify_user'
            hooks   = @(
                [PSCustomObject]@{
                    type    = 'command'
                    command = '.\bin\antigravity-notify.exe hook --event PreToolUse'
                    timeout = 10
                }
            )
        }
    )
    Stop = @(
        [PSCustomObject]@{
            type    = 'command'
            command = '.\bin\antigravity-notify.exe hook --event Stop'
            timeout = 10
        }
    )
}

if ($hooksObj.PSObject.Properties.Name -contains 'windows-notify') {
    $hooksObj.'windows-notify' = $hookEntry
} else {
    $hooksObj | Add-Member -NotePropertyName 'windows-notify' -NotePropertyValue $hookEntry
}

$hooksObj | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $hooksPath -Encoding UTF8
Write-Host "Registered lifecycle hooks in $hooksPath"

Write-Host "Sending test notification..."
& $binTarget test done
Write-Host "Done! antigravity-notify is active across all Antigravity projects."
