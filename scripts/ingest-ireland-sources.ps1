param(
    [string]$Catalog = "examples/ireland-source-catalog.json",
    [string]$Output = "evidence/ireland-source-snapshot.json"
)

$ErrorActionPreference = "Stop"
$items = Get-Content -Raw -LiteralPath $Catalog | ConvertFrom-Json
$out = @()
$retrieved = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
foreach ($item in $items) {
    $response = Invoke-WebRequest -Uri $item.url -UseBasicParsing -Headers @{ "User-Agent" = "economic-prv-source-ingester/0.2.3" }
    if ($response.StatusCode -lt 200 -or $response.StatusCode -ge 300) {
        throw "Source $($item.id) returned HTTP $($response.StatusCode)"
    }
    $stream = $response.RawContentStream
    $stream.Position = 0
    $hash = (Get-FileHash -InputStream $stream -Algorithm SHA256).Hash.ToLowerInvariant()
    $out += [pscustomobject]@{
        id = $item.id; title = $item.title; publisher = $item.publisher; url = $item.url
        jurisdiction = $item.jurisdiction; kind = $item.kind; published = $item.published
        effective_from = $item.effective_from; effective_to = $item.effective_to
        retrieved = $retrieved; http_status = $response.StatusCode; content_sha256 = $hash
    }
}
$parent = Split-Path -Parent $Output
if ($parent) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
$out | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $Output -Encoding utf8
Write-Output "Wrote $Output with $($out.Count) verified source records"
