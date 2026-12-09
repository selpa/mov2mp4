# mov2mp4

아이폰 등의 MOV 파일을 MP4로, HEIC/HEIF 사진을 JPG로 변환하는 Windows 프로그램입니다. 화면과 명령줄에서 모두 사용할 수 있습니다. 출력 파일은 원본과 같은 폴더에 만듭니다.

## 빌드 준비

- Rust 도구 체인 설치: <https://rustup.rs/>
- Windows SDK의 리소스 컴파일러(`rc.exe`)

FFmpeg과 HEIF 변환 도구, Rust 네이티브 UI는 실행 파일에 포함되어 있습니다. 사용하는 PC에는 Rust, FFmpeg 또는 WebView2 Runtime을 따로 설치할 필요가 없습니다.

실행 파일 아이콘은 검은 배경에 회색 `MOV`와 흰색 `MP4`를 두 줄로 배치한 [`assets/mov2mp4.ico`](assets/mov2mp4.ico)입니다. 16~256px 크기를 각각 그려 작은 아이콘의 글자 형태를 보존합니다. 큰 미리보기는 [`assets/mov2mp4.png`](assets/mov2mp4.png)입니다. 아이콘을 다시 만들려면 Python과 Pillow로 `python tools/generate_icon.py`를 실행하세요.

## 빌드

```powershell
cargo build --release
```

실행 파일은 `target\release\mov2mp4.exe`에 생성됩니다. 작업 폴더의 `mov2mp4.exe`는 배포용 복사본입니다. 다른 Windows PC에는 이 파일 하나만 복사하면 됩니다. 실행 파일 크기는 약 93MiB입니다. 필요한 변환 도구는 실행 시 임시 폴더에 풀어 사용한 뒤 삭제합니다.

## 화면에서 사용

![mov2mp4 프로그램 화면](assets/screenshot.jpg)

`mov2mp4.exe`를 인자 없이 실행하거나 파일 탐색기에서 두 번 클릭하면 네이티브 창이 열립니다. 파일 선택 또는 폴더 선택으로 MOV, HEIC, HEIF 파일을 추가한 뒤 **전체 변환·저장**을 누르세요. 각 파일의 **변환** 버튼으로 하나만 처리할 수도 있습니다. 파일을 창으로 끌어다 놓을 수도 있습니다. 폴더를 선택하면 해당 폴더 바로 아래의 지원 파일만 추가합니다. 목록에서 파일을 제거하거나 **목록 제외** 버튼으로 목록을 비울 수 있습니다. 파일별 완료 시간과 실패 이유가 목록에 표시되며, 결과 파일이 이미 있으면 **건너뜀**으로 표시합니다. 목록에 다섯 개 이상의 항목이 있으면 스크롤할 수 있습니다.

## GPS 위치 확인 및 등록

MOV, HEIC/HEIF, JPG/JPEG, PNG 파일을 목록에 추가하면 위치 정보가 있는 파일은 코럴색 위치 핀, 없는 파일은 회색 위치 핀으로 표시합니다. 코럴색 핀이나 **GPS** 버튼을 누르면 지도에서 해당 위치를 확인할 수 있습니다. 지도를 드래그하거나 마우스 휠로 확대·축소할 수 있지만, 지도 클릭으로 기록된 좌표를 바꿀 수는 없습니다.

GPS가 없는 파일은 다음 순서로 위치를 등록합니다.

1. 파일 목록에서 **GPS**를 누릅니다. 파일 목록을 유지한 채 오른쪽에 지도가 열립니다.
2. 지도를 클릭해 위치를 고르고 **이 위치 사용**을 누릅니다. 지도에서 선택한 점은 이 단계에서 아직 파일에 기록되지 않습니다.
3. MOV 또는 HEIC/HEIF는 해당 파일의 **변환**을, JPG/JPEG 또는 PNG는 **저장**을 누릅니다. 여러 파일을 처리할 때는 **전체 변환·저장**을 사용할 수 있습니다.

| 파일 종류 | GPS가 기록되는 파일 | 원본 처리 |
| --- | --- | --- |
| MOV | 변환된 MP4 | MOV 유지 |
| HEIC/HEIF | 변환된 JPG | HEIC/HEIF 유지 |
| JPG/JPEG, PNG | 선택한 이미지 | 원본 이미지에 기록 |

MOV/HEIC/HEIF의 결과 파일이 이미 있으면 새 변환을 하지 않고 해당 MP4/JPG에 선택한 위치를 추가합니다. JPG/JPEG와 PNG는 형식을 변환하지 않습니다. **지도 닫기**를 누르면 창이 원래 크기로 돌아옵니다. 지도 표시에는 인터넷 연결이 필요하며 타일은 로컬에 캐시됩니다. 지도 데이터: © OpenStreetMap contributors.

여러 이미지에 같은 위치를 지정하려면 GPS가 없는 JPG/JPEG, PNG, HEIC/HEIF 파일의 체크박스를 두 개 이상 선택하고 **같은 위치**를 누르세요. 지도에서 위치를 고른 뒤 **선택 이미지 저장**을 누르면 체크한 이미지만 처리합니다. JPG/JPEG와 PNG에는 원본에 위치를 기록하고, HEIC/HEIF는 JPG로 변환하면서 위치를 기록합니다. 기존 GPS가 있는 이미지는 선택 대상에서 제외됩니다.

## 명령줄에서 사용

```powershell
mov2mp4.exe a.mov
mov2mp4.exe *.mov
mov2mp4.exe "C:\Videos\*.mov"
mov2mp4.exe photo.heic
mov2mp4.exe photo.heif
mov2mp4.exe *.heic
mov2mp4.exe *.heif
mov2mp4.exe "C:\Photos\*.heic"
```

파일 경로 하나는 해당 파일을 처리합니다. `*.mov`, `*.heic`, `*.heif`는 현재 폴더에서 해당 확장자의 파일을 모두 처리합니다. `C:\Photos\*.heic`처럼 폴더도 지정할 수 있습니다. 하위 폴더는 검색하지 않으며 `.MOV`, `.HEIC`, `.HEIF`처럼 대문자 확장자도 포함합니다. 원본은 유지하고 MOV는 MP4, HEIC/HEIF는 JPG를 만듭니다. 기존 출력 파일은 덮어쓰지 않고 **건너뜀**으로 출력합니다. 한 파일이 실패해도 나머지 파일은 계속 처리하며, 변환이 실패하면 해당 임시 파일을 삭제합니다.

성공하면 `변환 : a.mov → a.mp4 [3.55 초]` 형식으로 한 줄만 출력합니다.

영상과 음성을 다시 인코딩하지 않고 MP4 컨테이너로 옮기므로 빠르고 화질 손실이 없습니다. 다만 입력 영상/음성 코덱이 MP4와 호환되지 않으면 변환이 실패할 수 있습니다. 이 프로그램은 첫 번째 영상 스트림과 모든 음성 스트림을 사용합니다.

HEIC/HEIF는 JPG 품질 92로 변환합니다. JPEG로 변환할 때는 압축에 따른 화질 손실이 있으며, 투명도와 일부 HEIF 고유 기능은 JPG에 담을 수 없습니다. 사진에 EXIF 정보가 있으면 변환 도구가 이를 JPG로 옮깁니다.

## 포함된 도구와 라이선스

내장 FFmpeg은 GPLv3 빌드입니다. 라이선스 전문은 `mov2mp4.exe --license` 명령이나 [`vendor/FFMPEG_LICENSE.txt`](vendor/FFMPEG_LICENSE.txt)에서 확인할 수 있습니다. 이 실행 파일을 다른 사람에게 배포할 경우 FFmpeg의 라이선스와 해당 빌드의 소스 코드 제공 의무를 확인해야 합니다. FFmpeg의 [라이선스 안내](https://ffmpeg.org/legal.html)를 참고하세요.

HEIC/HEIF 변환에는 [libheif](https://github.com/strukturag/libheif)의 Windows 빌드와 `heif-dec`를 포함합니다. libheif 라이브러리는 LGPL, 예제 프로그램은 MIT 라이선스입니다. 라이선스 전문은 [`vendor/LIBHEIF_LICENSE.txt`](vendor/LIBHEIF_LICENSE.txt)와 `mov2mp4.exe --license`에서 확인할 수 있습니다. 압축 해제에는 [7-Zip](https://www.7-zip.org)의 `7zr.exe`를 포함합니다. 재배포할 때는 함께 포함된 코덱 라이브러리의 라이선스도 확인하세요.
