export interface NativeContextMenuCopy {
  openInNewTab: string;
  openInButler: string;
  openInBrowser: (name: string) => string;
  copyLink: string;
  copy: string;
  quoteInChat: string;
  selectAll: string;
  paste: string;
  downloadLink: string;
  openImage: string;
  saveImage: string;
  copyImage: string;
  copyImageAddress: string;
  attachImage: string;
  openVideo: string;
  saveVideo: string;
  copyVideoAddress: string;
  openAudio: string;
  saveAudio: string;
  copyAudioAddress: string;
  undo: string;
  redo: string;
  cut: string;
  pasteAndMatchStyle: string;
  search: (text: string) => string;
  back: string;
  forward: string;
  reload: string;
  attachView: string;
  print: string;
  inspect: string;
}

export function nativeContextMenuCopy(language?: string | null): NativeContextMenuCopy;
