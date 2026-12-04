@echo off
rem Builds Fridae into dist\Fridae (needs Rust, and: python -m pip install pyinstaller numpy pillow opencv-python "fastembed==0.9.*" "qdrant-client==1.20.*" "graphifyy==0.9.123")
cd /d "%~dp0"
python "%~dp0build_app.py" %*
