# SpaceBench gate. Runs every gate and prints PASS or FAIL for each.
#
# Usage, from any directory:
#   pwsh -NoProfile -File scripts/check.ps1
#
# Gates:
#   - physics: full workspace tests (core + dock conformance)
#   - clippy: native (--all-targets) and wasm32 (--lib) with -D warnings
#   - determinism: Step 1 ABI probe + 15 scripted native-vs-Wasm pairs
#   - dock_parity: Step 2 6-tier closed-loop native-vs-Wasm + bidirectional
#                  cross-target action-log replay across all 5 hashes
#   - text_parity: Step 3 native-vs-Wasm Ticks text per tier, plus the Wasm text-error cases
#   - certification: 180/180 public certification flights (6 tiers x 30 seeds)
#
# Every gate runs even when an earlier one fails. Exit code 1 if any gate fails, else 0.

$ErrorActionPreference = 'Continue'
$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root

function Invoke-Tool {
    param(
        [Parameter(Mandatory = $true)][string]$FilePath,
        [string[]]$Arguments = @()
    )
    Write-Host ('> ' + $FilePath + ' ' + ($Arguments -join ' '))
    $exitCode = -1
    $lines = @()
    try {
        $raw = @(& $FilePath @Arguments 2>&1)
        $exitCode = $LASTEXITCODE
        $lines = @($raw | ForEach-Object { "$_" })
    }
    catch {
        $lines = @("could not run $FilePath : $($_.Exception.Message)")
    }
    foreach ($line in $lines) { Write-Host ('  ' + $line) }
    Write-Host ('  exit code: ' + $exitCode)
    return [pscustomobject]@{ ExitCode = $exitCode; Lines = $lines }
}

function Invoke-Gate {
    param([string]$Name, [scriptblock]$Body)
    Write-Host ''
    Write-Host ('== gate: ' + $Name)
    try {
        return [bool](& $Body)
    }
    catch {
        Write-Host ('  gate error: ' + $_.Exception.Message)
        return $false
    }
}

function Invoke-PhysicsGate {
    $test = Invoke-Tool -FilePath 'cargo' -Arguments @('test', '--locked', '--workspace')
    $passed = 0
    foreach ($line in $test.Lines) {
        if ($line -match '^\s*test result: \S+\. (\d+) passed') { $passed += [int]$Matches[1] }
    }
    Write-Host ('  passed tests across all test result lines: ' + $passed)
    return (($test.ExitCode -eq 0) -and ($passed -gt 0))
}

function Invoke-ClippyGate {
    $native = Invoke-Tool -FilePath 'cargo' -Arguments @('clippy', '--workspace', '--all-targets', '--locked', '--', '-D', 'warnings')
    $wasm = Invoke-Tool -FilePath 'cargo' -Arguments @('clippy', '--workspace', '--lib', '--locked', '--target', 'wasm32-unknown-unknown', '--', '-D', 'warnings')
    return (($native.ExitCode -eq 0) -and ($wasm.ExitCode -eq 0))
}

function Get-TargetDirectory {
    try {
        $json = @(& cargo metadata --no-deps --format-version 1 --locked 2>$null)
        if ($LASTEXITCODE -ne 0) { return $null }
        $meta = ($json -join "`n") | ConvertFrom-Json
        return [string]$meta.target_directory
    }
    catch {
        return $null
    }
}

function Test-Probe {
    param($Result)
    return (($Result.ExitCode -eq 0) -and ($Result.Lines.Count -eq 1) -and ($Result.Lines[0] -ceq 'fedcba9876543210'))
}

function Get-RunHash {
    param([string]$FilePath, [string[]]$Arguments)
    $result = Invoke-Tool -FilePath $FilePath -Arguments $Arguments
    if (($result.ExitCode -eq 0) -and ($result.Lines.Count -eq 1) -and ($result.Lines[0] -cmatch '^[0-9a-f]{16}$')) {
        return $result.Lines[0]
    }
    return $null
}

function Get-SingleLine {
    param([string]$FilePath, [string[]]$Arguments)
    $result = Invoke-Tool -FilePath $FilePath -Arguments $Arguments
    if (($result.ExitCode -eq 0) -and ($result.Lines.Count -eq 1)) {
        return $result.Lines[0]
    }
    return $null
}

function Get-RunPair {
    param([long]$Seed, [long]$Ticks)
    $native = $null
    if ($script:Det.NativeBuilt) {
        $native = Get-RunHash -FilePath $script:Det.NativeExe -Arguments @("$Seed", "$Ticks")
    }
    $node = $null
    if ($script:Det.WasmBuilt) {
        $node = Get-RunHash -FilePath 'node' -Arguments @($script:Det.NodeScript, $script:Det.WasmFile, "$Seed", "$Ticks")
    }
    return [pscustomobject]@{ Native = $native; Node = $node }
}

function Get-PairStatus {
    param($Pair)
    if (($null -eq $Pair.Native) -or ($null -eq $Pair.Node)) { return 'invalid' }
    if ($Pair.Native -ceq $Pair.Node) { return 'match' }
    return 'differ'
}

function Format-Side {
    param($Value, [bool]$Built)
    if (-not $Built) { return 'skipped' }
    if ($null -eq $Value) { return 'FAIL' }
    return [string]$Value
}

function Find-FirstDifference {
    param([long]$Seed, [long]$DifferAt)
    $zero = Get-PairStatus (Get-RunPair -Seed $Seed -Ticks 0)
    if ($zero -eq 'differ') { return [long]0 }
    if ($zero -eq 'invalid') { return $null }
    [long]$low = 0
    [long]$high = $DifferAt
    while (($high - $low) -gt 1) {
        [long]$mid = $low + [math]::Floor(($high - $low) / 2)
        $status = Get-PairStatus (Get-RunPair -Seed $Seed -Ticks $mid)
        Write-Host ('  bisect seed=' + $Seed + ' ticks=' + $mid + ' -> ' + $status)
        if ($status -eq 'invalid') { return $null }
        if ($status -eq 'differ') { $high = $mid } else { $low = $mid }
    }
    return [long]$high
}

function Invoke-DeterminismGate {
    $ok = $true
    $targetDir = Get-TargetDirectory
    if ([string]::IsNullOrEmpty($targetDir)) {
        Write-Host '  cargo metadata failed, so the artifact paths are unknown'
        return $false
    }
    $exeSuffix = ''
    if ($IsWindows) { $exeSuffix = '.exe' }
    $script:Det = @{
        NativeExe   = (Join-Path (Join-Path $targetDir 'release') ('native_hash' + $exeSuffix))
        WasmFile    = (Join-Path (Join-Path (Join-Path $targetDir 'wasm32-unknown-unknown') 'release') 'spacebench_wasm.wasm')
        NodeScript  = (Join-Path (Join-Path $root 'scripts') 'wasm_hash.mjs')
        NativeBuilt = $false
        WasmBuilt   = $false
    }

    Write-Host '  step a: build the wasm library'
    $buildWasm = Invoke-Tool -FilePath 'cargo' -Arguments @('build', '--locked', '-p', 'spacebench-wasm', '--lib', '--release', '--target', 'wasm32-unknown-unknown')
    $script:Det.WasmBuilt = (($buildWasm.ExitCode -eq 0) -and (Test-Path -LiteralPath $script:Det.WasmFile))
    if (-not $script:Det.WasmBuilt) { $ok = $false }

    Write-Host '  step b: build the native hash runner'
    $buildNative = Invoke-Tool -FilePath 'cargo' -Arguments @('build', '--locked', '-p', 'spacebench-wasm', '--bin', 'native_hash', '--release')
    $script:Det.NativeBuilt = (($buildNative.ExitCode -eq 0) -and (Test-Path -LiteralPath $script:Det.NativeExe))
    if (-not $script:Det.NativeBuilt) { $ok = $false }

    Write-Host '  step c: ABI probe on both sides'
    $nativeProbe = $false
    if ($script:Det.NativeBuilt) {
        $probe = Invoke-Tool -FilePath $script:Det.NativeExe -Arguments @('--probe')
        $nativeProbe = Test-Probe $probe
    }
    $nodeProbe = $false
    if ($script:Det.WasmBuilt) {
        $probe = Invoke-Tool -FilePath 'node' -Arguments @($script:Det.NodeScript, $script:Det.WasmFile, '--probe')
        $nodeProbe = Test-Probe $probe
    }
    Write-Host ('  probe native=' + $nativeProbe + ' node=' + $nodeProbe)
    if (-not ($nativeProbe -and $nodeProbe)) { $ok = $false }

    Write-Host '  step d: Step 1 scripted runs on both sides (15 pairs)'
    $seeds = @([long]1, [long]2, [long]3735928559)
    $tickCounts = @([long]0, [long]1, [long]7, [long]1000, [long]200000)
    foreach ($seed in $seeds) {
        $firstDiffer = $null
        foreach ($ticks in $tickCounts) {
            $pair = Get-RunPair -Seed $seed -Ticks $ticks
            $status = Get-PairStatus $pair
            $nativeText = Format-Side $pair.Native $script:Det.NativeBuilt
            $nodeText = Format-Side $pair.Node $script:Det.WasmBuilt
            Write-Host ('  run seed=' + $seed + ' ticks=' + $ticks + ' native=' + $nativeText + ' node=' + $nodeText + ' -> ' + $status)
            if ($status -ne 'match') { $ok = $false }
            if (($status -eq 'differ') -and ($null -eq $firstDiffer)) { $firstDiffer = $ticks }
        }
        if ($null -ne $firstDiffer) {
            Write-Host ('  step e: bisecting seed=' + $seed + ' from ticks=' + $firstDiffer)
            $first = Find-FirstDifference -Seed $seed -DifferAt $firstDiffer
            if ($null -eq $first) {
                Write-Host ('  step e: seed=' + $seed + ' bisect stopped because a run failed')
            }
            else {
                Write-Host ('  first differing tick count for seed=' + $seed + ': ' + $first)
            }
        }
    }
    return $ok
}

function Invoke-DockParityGate {
    if (($null -eq $script:Det) -or (-not $script:Det.NativeBuilt) -or (-not $script:Det.WasmBuilt)) {
        Write-Host '  skipped (native_hash or wasm artifact missing)'
        return $false
    }
    $ok = $true
    $tmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ('spacebench-parity-' + [System.Guid]::NewGuid().ToString('N'))
    $null = New-Item -ItemType Directory -Path $tmpDir -Force
    try {
        foreach ($tier in @(1, 2, 3, 4, 5, 6)) {
            $nLog = Join-Path $tmpDir ('native_t' + $tier + '.log')
            $wLog = Join-Path $tmpDir ('wasm_t' + $tier + '.log')
            $nOut = Get-SingleLine -FilePath $script:Det.NativeExe -Arguments @('--dock', "$tier", '0', '--dump-log', $nLog)
            $wOut = Get-SingleLine -FilePath 'node' -Arguments @($script:Det.NodeScript, $script:Det.WasmFile, '--dock', "$tier", '0', '--dump-log', $wLog)
            $wRep = Get-SingleLine -FilePath 'node' -Arguments @($script:Det.NodeScript, $script:Det.WasmFile, '--replay', "$tier", '0', $nLog)
            $nRep = Get-SingleLine -FilePath $script:Det.NativeExe -Arguments @('--replay', "$tier", '0', $wLog)

            $dockedOk = ($null -ne $nOut) -and ($nOut.StartsWith('outcome=Docked holds=7 violations=0 ', [System.StringComparison]::Ordinal))
            if ($dockedOk -and ($nOut -ceq $wOut) -and ($nOut -ceq $wRep) -and ($wOut -ceq $nRep)) {
                Write-Host ('  tier=' + $tier + ' seed=0 closed-loop+cross-replay -> match (' + $nOut + ')')
            }
            else {
                Write-Host ('  tier=' + $tier + ' seed=0 -> FAIL')
                Write-Host ('    native:      ' + $nOut)
                Write-Host ('    wasm:        ' + $wOut)
                Write-Host ('    wasm_replay: ' + $wRep)
                Write-Host ('    nat_replay:  ' + $nRep)
                $ok = $false
            }
        }
    }
    finally {
        Remove-Item -LiteralPath $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
    }
    return $ok
}

function Invoke-TextParityGate {
    if (($null -eq $script:Det) -or (-not $script:Det.NativeBuilt) -or (-not $script:Det.WasmBuilt)) {
        Write-Host '  skipped (native_hash or wasm artifact missing)'
        return $false
    }
    $ok = $true
    Write-Host ('  wasm bytes: ' + (Get-Item -LiteralPath $script:Det.WasmFile).Length)
    $tmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ('spacebench-text-' + [System.Guid]::NewGuid().ToString('N'))
    $null = New-Item -ItemType Directory -Path $tmpDir -Force
    try {
        foreach ($tier in @(1, 2, 3, 4, 5, 6)) {
            $actions = Join-Path $tmpDir ('native_text_t' + $tier + '.actions')
            $nText = Get-SingleLine -FilePath $script:Det.NativeExe -Arguments @('--text', "$tier", '0', '--dump-actions', $actions)
            $wText = Get-SingleLine -FilePath 'node' -Arguments @($script:Det.NodeScript, $script:Det.WasmFile, '--text', "$tier", '0', $actions)
            $nDock = Get-SingleLine -FilePath $script:Det.NativeExe -Arguments @('--dock', "$tier", '0')

            $dockedOk = ($null -ne $nText) -and ($nText.StartsWith('outcome=Docked holds=7 violations=0 ', [System.StringComparison]::Ordinal))
            $nBase = $null
            if ($null -ne $nText) {
                $cut = $nText.LastIndexOf(' text_fnv=', [System.StringComparison]::Ordinal)
                if ($cut -ge 0) { $nBase = $nText.Substring(0, $cut) }
            }
            if ($dockedOk -and ($nText -ceq $wText) -and ($nBase -ceq $nDock)) {
                Write-Host ('  tier=' + $tier + ' seed=0 text native+wasm -> match (' + $nText + ')')
            }
            else {
                Write-Host ('  tier=' + $tier + ' seed=0 text -> FAIL')
                Write-Host ('    native text: ' + $nText)
                Write-Host ('    wasm text:   ' + $wText)
                Write-Host ('    native dock: ' + $nDock)
                $ok = $false
            }
        }
    }
    finally {
        Remove-Item -LiteralPath $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
    }
    Write-Host '  text-errors (wasm):'
    $textErrors = Invoke-Tool -FilePath 'node' -Arguments @($script:Det.NodeScript, $script:Det.WasmFile, '--text-errors')
    if ($textErrors.ExitCode -ne 0) { $ok = $false }
    return $ok
}

function Invoke-CertificationGate {
    if (($null -eq $script:Det) -or (-not $script:Det.NativeBuilt)) {
        Write-Host '  skipped (native_hash missing)'
        return $false
    }
    $cert = Invoke-Tool -FilePath $script:Det.NativeExe -Arguments @('--certify')
    $hasTotal = $false
    foreach ($line in $cert.Lines) {
        if ($line -ceq 'certify total=180/180') { $hasTotal = $true }
    }
    return (($cert.ExitCode -eq 0) -and $hasTotal)
}

Write-Host '== tool versions'
foreach ($tool in @('rustc', 'cargo', 'node')) {
    $null = Invoke-Tool -FilePath $tool -Arguments @('--version')
}

$gatePhysics = Invoke-Gate -Name 'physics' -Body { Invoke-PhysicsGate }
$gateClippy = Invoke-Gate -Name 'clippy' -Body { Invoke-ClippyGate }
$gateDeterminism = Invoke-Gate -Name 'determinism' -Body { Invoke-DeterminismGate }
$gateDockParity = Invoke-Gate -Name 'dock_parity' -Body { Invoke-DockParityGate }
$gateTextParity = Invoke-Gate -Name 'text_parity' -Body { Invoke-TextParityGate }
$gateCertification = Invoke-Gate -Name 'certification' -Body { Invoke-CertificationGate }

$results = [ordered]@{
    physics       = $gatePhysics
    clippy        = $gateClippy
    determinism   = $gateDeterminism
    dock_parity   = $gateDockParity
    text_parity   = $gateTextParity
    certification = $gateCertification
}
Write-Host ''
$anyFailed = $false
foreach ($name in $results.Keys) {
    if ($results[$name]) {
        Write-Host ('PASS ' + $name)
    }
    else {
        Write-Host ('FAIL ' + $name)
        $anyFailed = $true
    }
}
if ($anyFailed) { exit 1 }
exit 0
