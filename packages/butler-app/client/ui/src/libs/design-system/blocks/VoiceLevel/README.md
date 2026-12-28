# VoiceLevel

Displays the latest 40 microphone levels in a recording toolbar. Pass levels from 0 to 1 with the newest last. The bars scale vertically and skip transitions under reduced motion.

```tsx
<VoiceLevel levels={[0.2, 0.4, 0.8, 0.6, 0.2]} />
```

The bars are hidden from assistive technology. Announce changes in recording state separately.
