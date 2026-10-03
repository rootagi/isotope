﻿# ==============================================================================
#  ISOTOPE - Automated Installer & Setup Script (Windows PowerShell)
#  v4.0.0 - Post-Quantum Secure Messaging over Tor
#  Run as Administrator in PowerShell:  .\install.ps1
# ==============================================================================

#Requires -Version 5.1

param(
    [switch]$SkipTor,
    [switch]$SkipBuild,
    [switch]$SkipInstall
)

# -- Strict mode ----------------------------------------------------------------
Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

# -- Colors and helpers ---------------------------------------------------------
function Write-Info    { param([string]$Msg) Write-Host "[INFO]  $Msg" -ForegroundColor Cyan }
function Write-Success { param([string]$Msg) Write-Host "[OK]    $Msg" -ForegroundColor Green }
function Write-Warn    { param([string]$Msg) Write-Host "[WARN]  $Msg" -ForegroundColor Yellow }
function Write-Fail    { param([string]$Msg) Write-Host "[ERROR] $Msg" -ForegroundColor Red; exit 1 }
function Write-Step    { param([string]$Msg) Write-Host "`n== $Msg " -ForegroundColor Cyan -NoNewline; Write-Host "" }
function Write-Divider { Write-Host ("-" * 52) -ForegroundColor DarkGray }

function Write-Banner {
    Write-Host @"

  ___  ____   ___ _____ ___  ____  _____ 
 |_ _|/ ___| / _ \_   _/ _ \|  _ \| ____|
  | | \___ \| | | || || | | | |_) |  _|  
  | |  ___) | |_| || || |_| |  __/| |___ 
 |___|____/ \___/ |_| \___/|_|   |_____|

       Post-Quantum Secure Messaging over Tor - v4.0.0
       Automated Installer for Windows
"@ -ForegroundColor Magenta
}

# -- Check if running as Administrator -----------------------------------------
function Test-Admin {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]$identity
    return $principal.IsInRole([Security.Principal.WindowsBuiltinRole]::Administrator)
}

# -- Detect Script Root ---------------------------------------------------------
$ScriptRoot = Split-Path -Parent $MyInvocation.MyCommand.Definition

# -- Install Chocolatey (package manager) ---------------------------------------
function Install-Choco {
    Write-Step "Checking Chocolatey Package Manager"
    if (Get-Command choco -ErrorAction SilentlyContinue) {
        Write-Success "Chocolatey already installed: $(choco --version)"
        return
    }
    Write-Info "Installing Chocolatey..."
    Set-ExecutionPolicy Bypass -Scope Process -Force
    [System.Net.ServicePointManager]::SecurityProtocol = [System.Net.SecurityProtocolType]::Tls12
    Invoke-Expression ((New-Object System.Net.WebClient).DownloadString('https://community.chocolatey.org/install.ps1'))
    # Refresh PATH
    $env:PATH = [System.Environment]::GetEnvironmentVariable("Path", "Machine") + ";" + [System.Environment]::GetEnvironmentVariable("Path", "User")
    Write-Success "Chocolatey installed."
}

# -- Install Git ----------------------------------------------------------------
function Install-Git {
    Write-Step "Checking Git"
    if (Get-Command git -ErrorAction SilentlyContinue) {
        Write-Success "Git already installed: $(git --version)"
        return
    }
    Write-Info "Installing Git via Chocolatey..."
    choco install git -y --no-progress
    $env:PATH = [System.Environment]::GetEnvironmentVariable("Path", "Machine") + ";" + [System.Environment]::GetEnvironmentVariable("Path", "User")
    Write-Success "Git installed."
}

# -- Install Rust ---------------------------------------------------------------
function Install-Rust {
    Write-Step "Checking Rust Toolchain"
    if (Get-Command cargo -ErrorAction SilentlyContinue) {
        Write-Success "Rust already installed: $(cargo --version)"
        Write-Info "Updating Rust to latest stable..."
        rustup update stable 2>$null
        return
    }

    Write-Info "Downloading rustup-init.exe..."
    $rustupPath = "$env:TEMP\rustup-init.exe"
    Invoke-WebRequest -Uri "https://win.rustup.rs/x86_64" -OutFile $rustupPath -UseBasicParsing

    Write-Info "Installing Rust (stable, MSVC toolchain)..."
    & $rustupPath -y --default-toolchain stable --default-host x86_64-pc-windows-msvc 2>&1

    # Add cargo to current session PATH
    $env:PATH += ";$env:USERPROFILE\.cargo\bin"
    Write-Success "Rust installed: $(cargo --version)"
}

# -- Install Visual Studio Build Tools (required for Rust MSVC) ----------------
function Install-BuildTools {
    Write-Step "Checking Visual Studio Build Tools"
    $vsWhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    if (Test-Path $vsWhere) {
        $vsInstalls = & $vsWhere -latest -products * -requires Microsoft.VisualCpp.Tools.HostX64.TargetX64 2>$null
        if ($vsInstalls) {
            Write-Success "Visual Studio Build Tools already present."
            return
        }
    }

    Write-Info "Installing Visual Studio Build Tools (C++ workload)..."
    Write-Info "This downloads a ~2 GB installer. Please wait..."
    $vsInstallerUrl = "https://aka.ms/vs/17/release/vs_BuildTools.exe"
    $vsInstallerPath = "$env:TEMP\vs_BuildTools.exe"
    Invoke-WebRequest -Uri $vsInstallerUrl -OutFile $vsInstallerPath -UseBasicParsing

    Start-Process -FilePath $vsInstallerPath -ArgumentList @(
        "--quiet",
        "--wait",
        "--norestart",
        "--add", "Microsoft.VisualStudio.Workload.VCTools",
        "--add", "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
        "--add", "Microsoft.VisualStudio.Component.Windows10SDK"
    ) -Wait

