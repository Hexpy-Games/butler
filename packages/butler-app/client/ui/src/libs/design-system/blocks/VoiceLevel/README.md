# VoiceLevel

Draws 2px bars with 2px gaps at any width. Quiet levels are dots. Louder levels are taller and darker. With `live`, append levels from 0 to 1 to the same array at `VOICE_LEVELS_PER_SECOND`. The bars scroll or step with reduced motion.

```tsx
<VoiceLevel levels={[0.2, 0.4, 0.8, 0.6, 0.2]} />
```

The bars are hidden from assistive technology. Announce changes in recording state separately.
