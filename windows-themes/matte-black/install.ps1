# Tema Matte Black (do Omarchy) para o Windows 11.
# Instala: papel de parede, modo escuro, cor de destaque laranja,
# esquema de cores do Windows Terminal e tema do VS Code.
# Não precisa de administrador. Tudo fica na sua conta de usuário.

$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$schemeName = 'Matte Black'

function Write-Step($msg) { Write-Host "-> $msg" -ForegroundColor DarkYellow }

# Lê um settings.json, aplica uma mudança e grava de volta (com backup).
# Arquivos com comentários (//) não são lidos pelo PowerShell 5: nesse caso
# o script avisa e não mexe no arquivo.
function Update-JsonFile($path, [scriptblock]$change) {
    if (-not (Test-Path $path)) { return $false }
    try {
        $json = Get-Content $path -Raw -Encoding UTF8 | ConvertFrom-Json
    } catch {
        Write-Host "   Não consegui ler $path (talvez tenha comentários). Ajuste manualmente." -ForegroundColor Yellow
        return $false
    }
    Copy-Item $path "$path.bak-matteblack" -Force
    & $change $json
    $out = $json | ConvertTo-Json -Depth 64
    [IO.File]::WriteAllText($path, $out, (New-Object Text.UTF8Encoding $false))
    return $true
}

function Set-Prop($obj, $name, $value) {
    $obj | Add-Member -NotePropertyName $name -NotePropertyValue $value -Force
}

# 1. Papel de parede
Write-Step 'Copiando o papel de parede'
$dataDir = Join-Path $env:LOCALAPPDATA 'MatteBlackTheme'
New-Item -ItemType Directory -Force $dataDir | Out-Null
$wallpaper = Join-Path $dataDir 'wallpaper.png'
Copy-Item (Join-Path $here 'wallpaper.png') $wallpaper -Force

# 2. Arquivo .theme (modo escuro + destaque #e68e0d + papel de parede)
Write-Step 'Criando o tema do Windows'
$themesDir = Join-Path $env:LOCALAPPDATA 'Microsoft\Windows\Themes'
New-Item -ItemType Directory -Force $themesDir | Out-Null
$themeFile = Join-Path $themesDir 'Matte Black.theme'
$theme = (Get-Content (Join-Path $here 'MatteBlack.theme.template') -Raw).Replace('__WALLPAPER__', $wallpaper)
[IO.File]::WriteAllText($themeFile, $theme, [Text.Encoding]::Unicode)

# 3. Windows Terminal: o esquema entra como "fragmento" (não altera nada seu)
Write-Step 'Adicionando o esquema de cores ao Windows Terminal'
$fragDir = Join-Path $env:LOCALAPPDATA 'Microsoft\Windows Terminal\Fragments\MatteBlack'
New-Item -ItemType Directory -Force $fragDir | Out-Null
Copy-Item (Join-Path $here 'windows-terminal.json') (Join-Path $fragDir 'matte-black.json') -Force

# ...e vira o padrão de todos os perfis
$wtSettings = @(
    "$env:LOCALAPPDATA\Packages\Microsoft.WindowsTerminal_8wekyb3d8bbwe\LocalState\settings.json",
    "$env:LOCALAPPDATA\Packages\Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe\LocalState\settings.json",
    "$env:LOCALAPPDATA\Microsoft\Windows Terminal\settings.json"
)
foreach ($p in $wtSettings) {
    $ok = Update-JsonFile $p {
        param($j)
        if ($j.profiles -is [array]) { return }
        if (-not $j.profiles) { Set-Prop $j 'profiles' ([pscustomobject]@{}) }
        if (-not $j.profiles.defaults) { Set-Prop $j.profiles 'defaults' ([pscustomobject]@{}) }
        Set-Prop $j.profiles.defaults 'colorScheme' $schemeName
    }
    if ($ok) { Write-Host "   Terminal configurado: $p" }
}

# 4. VS Code: a mesma extensão que o Omarchy usa (TahaYVR.matteblack)
$code = Get-Command code -ErrorAction SilentlyContinue
if ($code) {
    Write-Step 'Instalando o tema no VS Code'
    & code --install-extension TahaYVR.matteblack --force | Out-Null
    $vsSettings = "$env:APPDATA\Code\User\settings.json"
    if (Test-Path $vsSettings) {
        Update-JsonFile $vsSettings { param($j) Set-Prop $j 'workbench.colorTheme' $schemeName } | Out-Null
    } else {
        New-Item -ItemType Directory -Force (Split-Path $vsSettings) | Out-Null
        [IO.File]::WriteAllText($vsSettings, "{`n  `"workbench.colorTheme`": `"$schemeName`"`n}",
            (New-Object Text.UTF8Encoding $false))
    }
}

# 5. Aplica o tema (abre as Configurações por um instante)
Write-Step 'Aplicando o tema'
Start-Process $themeFile

Write-Host ''
Write-Host 'Pronto! Matte Black instalado.' -ForegroundColor DarkYellow
Write-Host 'Se o Windows Terminal ou o VS Code estiverem abertos, feche e abra de novo.'
