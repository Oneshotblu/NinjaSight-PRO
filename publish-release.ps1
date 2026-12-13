# Publishes the current version of NinjaSight Pro on GitHub (Oneshotblu/NinjaSight-PRO).
#   .\publish-release.ps1           builds dist\, commits, pushes and creates the release
#   .\publish-release.ps1 -DryRun   prints version, tag and release notes, changes nothing
#   .\publish-release.ps1 -Tag Foo  uses Foo instead of the next name in the convention
param(
    [switch]$DryRun,
    [string]$Tag
)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

$repo = 'Oneshotblu/NinjaSight-PRO'
$api = 'https://api.github.com'
$names = @('Alba', 'Burger', 'Chibi', 'Dalila', 'Eco', 'Fever', 'Garnet', 'Heracles', 'Imhotep',
    'Jagger', 'Kraken', 'Lynx', 'Mistral', 'Nova', 'Orion', 'Pixel', 'Quasar', 'Raven', 'Sirius',
    'Titan', 'Umbra', 'Vega', 'Wasabi', 'Xenon', 'Yeti', 'Zephyr')

# Current version, from Cargo.toml.
$version = (Select-String -Path 'Cargo.toml' -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $version) { throw 'version not found in Cargo.toml' }

# Token from Git Credential Manager; it is never printed.
$env:GIT_TERMINAL_PROMPT = '0'
$q = Join-Path $env:TEMP 'ninjasight-cred-query.txt'
[IO.File]::WriteAllText($q, "protocol=https`nhost=github.com`n`n", (New-Object Text.ASCIIEncoding))
$cred = (cmd /c "git credential fill < `"$q`"" 2>$null) -join "`n"
Remove-Item -LiteralPath $q -Force -ErrorAction SilentlyContinue
$secret = ($cred -split "`r?`n" | Where-Object { $_ -like 'password=*' } | Select-Object -First 1)
if (-not $secret) {
    throw 'No GitHub token found. Sign in to GitHub with git first (git push once from a terminal), then run this script again.'
}
$headers = @{
    'User-Agent'    = 'NinjaSight-Pro-publish'
    'Accept'        = 'application/vnd.github+json'
    'Authorization' = 'Bearer ' + $secret.Substring('password='.Length)
}

$me = Invoke-RestMethod -Uri "$api/user" -Headers $headers -Method Get
Write-Output "Signed in as $($me.login)"

# In PowerShell 5.1 Invoke-RestMethod restituisce l'array JSON come un solo oggetto, la pipe lo scompone.
$releases = @(Invoke-RestMethod -Uri "$api/repos/$repo/releases?per_page=30" -Headers $headers -Method Get | ForEach-Object { $_ })

# Already released?
$assetName = "NinjaSightPro-Setup-$version.exe"
foreach ($r in $releases) {
    foreach ($a in $r.assets) {
        if ($a.name -eq $assetName) {
            Write-Output "Version $version is already released ($($r.tag_name))"
            exit 0
        }
    }
}

# Previous release and its version (read from the setup asset name).
$previous = $releases | Where-Object { -not $_.draft } | Sort-Object { [datetime]$_.published_at } -Descending | Select-Object -First 1
$prevVersion = $null
if ($previous) {
    foreach ($a in $previous.assets) {
        if ($a.name -match '^NinjaSightPro-Setup-(\d+\.\d+\.\d+)\.exe$') { $prevVersion = $Matches[1]; break }
    }
}

# Tag: next name in the alphabetical sequence (Alba, Burger, ... Zephyr, then Alba2, ...).
if ($Tag) {
    $tag = $Tag
}
else {
    $lastTag = ''
    if ($previous) { $lastTag = [string]$previous.tag_name }
    $base = $lastTag -replace '\d+$', ''
    $index = -1
    for ($i = 0; $i -lt $names.Count; $i++) {
        if ($names[$i] -eq $base) { $index = $i }
    }
    $next = $index + 1
    if ($next -ge $names.Count) { $next = 0 }
    $tag = $names[$next]
    $used = @($releases | ForEach-Object { [string]$_.tag_name })
    if ($used -contains $tag) {
        $n = 2
        while ($used -contains ($tag + $n)) { $n++ }
        $tag = $tag + $n
    }
}

# Release notes: the "### New in X.Y.Z" sections newer than the previous release, newest first.
$sections = @()
$current = $null
foreach ($line in (Get-Content 'CHANGELOG.md' -Encoding UTF8)) {
    if ($line -match '^### New in (\d+\.\d+\.\d+)(.*)$') {
        $current = @{
            Version = [version]$Matches[1]
            Title   = ($Matches[1] + $Matches[2]).Trim()
            Lines   = New-Object System.Collections.ArrayList
        }
        $sections += $current
    }
    elseif ($line -match '^#{1,3} ') {
        $current = $null
    }
    elseif ($current -and $line -match '^\s*-\s+') {
        [void]$current.Lines.Add('- ' + ($line -replace '^\s*-\s+', ''))
    }
}

$selected = $sections | Where-Object {
    $_.Version -le [version]$version -and (-not $prevVersion -or $_.Version -gt [version]$prevVersion)
} | Sort-Object { $_.Version } -Descending

$noteLines = New-Object System.Collections.ArrayList
[void]$noteLines.Add("# NinjaSight Pro $version")
foreach ($s in $selected) {
    [void]$noteLines.Add('')
    [void]$noteLines.Add('## ' + $s.Title)
    foreach ($l in $s.Lines) { [void]$noteLines.Add($l) }
}
[void]$noteLines.Add('')
[void]$noteLines.Add("**Packages:** ``NinjaSightPro-Setup-$version.exe`` = installer and update in one click; ``NinjaSightPro-$version-Portable.zip`` = no installation.")
$notes = $noteLines -join "`n"

if ($DryRun) {
    Write-Output "Version: $version"
    if ($previous) {
        $shown = 'unknown'
        if ($prevVersion) { $shown = $prevVersion }
        Write-Output "Previous release: $($previous.tag_name) (version $shown)"
    }
    else {
        Write-Output 'Previous release: none'
    }
    Write-Output "Tag: $tag"
    Write-Output ''
    Write-Output $notes
    exit 0
}

# Build and publish.
& (Join-Path $PSScriptRoot 'build-dist.ps1')
if ($LASTEXITCODE -ne 0) { throw 'build-dist.ps1 failed' }

git add -A
if ($LASTEXITCODE -ne 0) { throw 'git add failed' }
$changes = git status --porcelain
if ($changes) {
    git commit -m "Release $version"
    if ($LASTEXITCODE -ne 0) { throw 'git commit failed' }
}
git push origin HEAD:main
if ($LASTEXITCODE -ne 0) { throw 'git push failed' }

$payload = @{
    tag_name         = $tag
    name             = $tag
    target_commitish = 'main'
    body             = $notes
    draft            = $false
    prerelease       = $false
} | ConvertTo-Json
$json = [System.Text.Encoding]::UTF8.GetBytes($payload)
$release = Invoke-RestMethod -Uri "$api/repos/$repo/releases" -Method Post -Headers $headers -ContentType 'application/json; charset=utf-8' -Body $json

foreach ($file in @("dist\NinjaSightPro-Setup-$version.exe", "dist\NinjaSightPro-$version-Portable.zip")) {
    if (-not (Test-Path $file)) { throw "missing $file (build-dist.ps1 should have created it)" }
    $name = Split-Path $file -Leaf
    $upload = "https://uploads.github.com/repos/$repo/releases/$($release.id)/assets?name=" + [uri]::EscapeDataString($name)
    Invoke-RestMethod -Uri $upload -Method Post -Headers $headers -ContentType 'application/octet-stream' -InFile $file | Out-Null
}

Write-Output $release.html_url
