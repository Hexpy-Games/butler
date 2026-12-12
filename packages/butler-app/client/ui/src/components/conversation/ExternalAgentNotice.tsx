import { appCopy, useAppLocale } from "@/app/copy.ts";
import { useButlerStore } from "@/app/store.ts";
import { appShellTheme } from "@/app/utils.ts";
import {
  Box,
  Button,
  Inline,
  Popover,
  PopoverContent,
  PopoverTrigger,
  Stack,
  Typo,
} from "@/butler-ds";

export function ExternalAgentNotice() {
  useAppLocale();
  const settings = useButlerStore((store) => store.settings);
  const copy = appCopy.conversation.externalNotice;

  return (
    <Inline gap="xs" cross="center" data-test-class="external-agent-notice">
      <Typo.Caption tone="tertiary">{copy.text}</Typo.Caption>
      <Popover>
        <PopoverTrigger asChild>
          <Button size="xs" variant="link" type="button">
            {copy.more}
          </Button>
        </PopoverTrigger>
        <PopoverContent
          align="end"
          theme={appShellTheme(settings)}
          data-menu-size="compact"
          side="bottom"
          sideOffset={6}
        >
          <Box padding="md">
            <Stack gap="sm">
              <Typo.Label weight="medium">{copy.heading}</Typo.Label>
              <Stack as="ul" gap="xs">
                {copy.items.map((item) => (
                  <Box key={item} as="li">
                    <Typo.Caption tone="secondary">{item}</Typo.Caption>
                  </Box>
                ))}
              </Stack>
            </Stack>
          </Box>
        </PopoverContent>
      </Popover>
    </Inline>
  );
}
