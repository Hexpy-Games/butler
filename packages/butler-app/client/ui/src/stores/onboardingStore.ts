import { create } from "zustand";

interface OnboardingStore {
  /** Settings › General "Run setup again" is open. */
  rerunOpen: boolean;
  openRerun: () => void;
  closeRerun: () => void;
}

export const useOnboardingStore = create<OnboardingStore>((set) => ({
  rerunOpen: false,
  openRerun: () => set({ rerunOpen: true }),
  closeRerun: () => set({ rerunOpen: false }),
}));
