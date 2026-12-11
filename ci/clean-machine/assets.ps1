# Downloads the assets of the clean-machine workflow's draft release (M7 T7.14) into -Into, and
# checks that version N's package is exactly the one T7.8 signed ($env:N_PACKAGE with
# $env:N_PACKAGE_SHA256). A draft is listed only to a token with push access; each asset is
# fetched by its API address, and curl does not send the token on to the storage host the API
# redirects to.
# Usage (in the workflow): ci\clean-machine\assets.ps1 -Repository <owner/name> -Release <tag> -Into <folder>
param(
    [Parameter(Mandatory = $true)][string]$Repository,
    [Parameter(Mandatory = $true)][string]$Release,
    [Parameter(Mandatory = $true)][string]$Into
)

. "$PSScriptRoot\common.ps1"

New-Item -ItemType Directory -Force -Path $Into | Out-Null
$ErrorActionPreference = "Continue"
# One release per line (pages of a JSON array each would not read as one document).
$listed = gh api "repos/$Repository/releases" --paginate --jq ".[]" 2>&1
$ErrorActionPreference = "Stop"
if ($LASTEXITCODE -ne 0) { Fail "the releases could not be listed: $listed" }
$found = @($listed | Where-Object { $_ -is [string] -and $_.StartsWith("{") } | ForEach-Object { $_ | ConvertFrom-Json } | Where-Object { $_.tag_name -eq $Release })
if ($found.Count -ne 1) { Fail "$($found.Count) releases have the tag $Release" }
Write-Host "release $Release (draft: $($found[0].draft)), made $($found[0].created_at)"
Write-Host $found[0].body
foreach ($asset in $found[0].assets) {
    $path = Join-Path $Into $asset.name
    & curl.exe --silent --show-error --fail --location --retry 3 `
        --header "Authorization: Bearer $env:GH_TOKEN" --header "Accept: application/octet-stream" `
        --output $path "https://api.github.com/repos/$Repository/releases/assets/$($asset.id)"
    if ($LASTEXITCODE -ne 0) { Fail "$($asset.name) was not downloaded (curl exit $LASTEXITCODE)" }
    $hash = (Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash.ToLowerInvariant()
    Write-Host "$($asset.name): $((Get-Item -LiteralPath $path).Length) bytes, SHA-256 $hash"
}
$n = Join-Path $Into $env:N_PACKAGE
if (-not (Test-Path -LiteralPath $n)) { Fail "the release has no $env:N_PACKAGE" }
if ((Get-FileHash -LiteralPath $n -Algorithm SHA256).Hash.ToLowerInvariant() -ne $env:N_PACKAGE_SHA256) { Fail "$env:N_PACKAGE is not version N's package" }
foreach ($needed in "delego-verify.exe") {
    if (-not (Test-Path -LiteralPath (Join-Path $Into $needed))) { Fail "the release has no $needed" }
}
