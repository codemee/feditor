param(
    [ValidateSet('Visual', 'Hwnd', 'Gl')]
    [string]$Mode = 'Visual',
    [string]$Executable = (Join-Path $PSScriptRoot '../target/debug/feditor.exe'),
    [string]$Document = (Join-Path $PSScriptRoot '../docs/dx12-resize-experiment.md')
)

$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Executable).Path
$source = (Resolve-Path -LiteralPath $Document).Path
$logDir = Join-Path $PSScriptRoot '../target/resize-experiment'
New-Item -ItemType Directory -Path $logDir -Force | Out-Null
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss-fff'
$sample = Join-Path (Resolve-Path -LiteralPath $logDir).Path "$Mode-$stamp.md"
Copy-Item -LiteralPath $source -Destination $sample
$log = Join-Path $logDir "$Mode-$stamp.log"
$names = @('WGPU_BACKEND', 'WGPU_DX12_PRESENTATION_SYSTEM', 'FEDITOR_RENDER_DIAGNOSTICS')
$saved = @{}
foreach ($name in $names) {
    $saved[$name] = [Environment]::GetEnvironmentVariable($name, 'Process')
}
try {
    $env:FEDITOR_RENDER_DIAGNOSTICS = '1'
    $env:WGPU_BACKEND = if ($Mode -eq 'Gl') { 'gl' } else { 'dx12' }
    $env:WGPU_DX12_PRESENTATION_SYSTEM = if ($Mode -eq 'Hwnd') { 'Hwnd' } else { 'Visual' }
    # Each launch is standalone; it must not forward the file to a production window.
    $process = Start-Process -FilePath $exe -ArgumentList @(
        '--new-window', '--instance', "resize-$($Mode.ToLowerInvariant())", ('"' + $sample + '"')
    ) -WindowStyle Normal -RedirectStandardError $log -PassThru
    Write-Output "$Mode : PID $($process.Id); log: $log"
} finally {
    foreach ($name in $names) {
        if ($null -eq $saved[$name]) {
            Remove-Item -LiteralPath "Env:$name" -ErrorAction SilentlyContinue
        } else {
            [Environment]::SetEnvironmentVariable($name, $saved[$name], 'Process')
        }
    }
}
