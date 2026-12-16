// 逸云版预设列表：只显示官方预设与“自定义网关”。
// 开关 VITE_EYUN_ONLY_OFFICIAL_PRESETS 在正式构建与开发模式下由 src/.env.* 开启，
// 单元测试默认关闭（上游测试按上游行为运行），这里逐个测试打开它。
import { useState } from "react";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type { ProviderCategory } from "@/types";
import {
  ProviderPresetSelector,
  type PresetEntry,
} from "@/components/providers/forms/ProviderPresetSelector";
import {
  PresetStepContext,
  type PresetStepState,
} from "@/components/providers/forms/presetStep";

function preset(
  name: string,
  category: ProviderCategory,
  websiteUrl: string,
  extra: Record<string, unknown> = {},
) {
  return {
    name,
    websiteUrl,
    settingsConfig: {},
    category,
    ...extra,
  } as PresetEntry["preset"];
}

const entries: PresetEntry[] = [
  {
    id: "gamma",
    preset: preset("Gamma", "aggregator", "https://api.gamma.com"),
  },
  {
    id: "alpha",
    preset: preset("Alpha Raw", "official", "https://alpha.example.com", {
      nameKey: "preset.alpha",
    }),
  },
  {
    id: "bedrock",
    preset: preset("AWS Bedrock", "cloud_provider", "https://aws.amazon.com"),
  },
  {
    id: "copilot",
    preset: preset("GitHub Copilot", "third_party", "https://github.com", {
      providerType: "github_copilot",
    }),
  },
];

function Harness({
  onPresetChange,
  onUniversalPresetSelect,
}: {
  onPresetChange: (id: string) => void;
  onUniversalPresetSelect?: React.ComponentProps<
    typeof ProviderPresetSelector
  >["onUniversalPresetSelect"];
}) {
  const [step, setStep] = useState<"pick" | "form">("pick");
  const [host, setHost] = useState<HTMLDivElement | null>(null);
  const [selected, setSelected] = useState<string | null>("custom");
  const state: PresetStepState = {
    appId: "claude",
    step,
    setStep,
    host,
    registerSelector: () => () => undefined,
  };
  return (
    <PresetStepContext.Provider value={state}>
      {step === "pick" && <div data-testid="host" ref={setHost} />}
      <ProviderPresetSelector
        selectedPresetId={selected}
        presetEntries={entries}
        onUniversalPresetSelect={onUniversalPresetSelect}
        onPresetChange={(id) => {
          setSelected(id);
          onPresetChange(id);
        }}
      />
    </PresetStepContext.Provider>
  );
}

const enableEyunFilter = () =>
  vi.stubEnv("VITE_EYUN_ONLY_OFFICIAL_PRESETS", "1");

describe("ProviderPresetSelector（逸云版）", () => {
  beforeAll(() => {
    // Radix Select 打开时会滚动到选中项，jsdom 没有 scrollIntoView
    Element.prototype.scrollIntoView ??= vi.fn();
  });

  afterEach(() => {
    vi.unstubAllEnvs();
  });

  it("keeps upstream behavior when the switch is off", async () => {
    render(<Harness onPresetChange={vi.fn()} />);
    const host = await screen.findByTestId("host");
    expect(
      within(host).getByRole("button", { name: "GitHub Copilot" }),
    ).toBeInTheDocument();
    expect(
      within(host).getByRole("button", { name: "AWS Bedrock" }),
    ).toBeInTheDocument();
  });

  it("shows only official presets and still picks one", async () => {
    enableEyunFilter();
    const user = userEvent.setup();
    const onPresetChange = vi.fn();
    render(<Harness onPresetChange={onPresetChange} />);
    const host = await screen.findByTestId("host");

    expect(
      within(host)
        .getAllByRole("heading")
        .map((heading) => heading.textContent),
    ).toEqual(["providerPreset.group.login"]);
    const login = within(host).getByRole("region", {
      name: "providerPreset.group.login",
    });
    expect(
      within(login)
        .getAllByRole("button")
        .map((button) => button.getAttribute("aria-label")),
    ).toEqual(["preset.alpha"]);
    expect(
      within(host).queryByRole("button", { name: "GitHub Copilot" }),
    ).not.toBeInTheDocument();
    expect(
      within(host).queryByRole("button", { name: "AWS Bedrock" }),
    ).not.toBeInTheDocument();

    await user.click(
      within(host).getByRole("button", { name: "preset.alpha" }),
    );
    expect(onPresetChange).toHaveBeenCalledWith("alpha");
    expect(screen.queryByTestId("host")).not.toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "providerPreset.change" }),
    ).toBeInTheDocument();
  });

  it("reports no results when searching for a hidden preset", async () => {
    enableEyunFilter();
    const user = userEvent.setup();
    render(<Harness onPresetChange={vi.fn()} />);
    const host = await screen.findByTestId("host");

    await user.type(
      within(host).getByRole("textbox", {
        name: "providerPreset.searchAriaLabel",
      }),
      "Gamma",
    );
    expect(
      within(host).getByText("providerPreset.noResults"),
    ).toBeInTheDocument();
  });

  it("offers only the custom gateway in the universal preset category", async () => {
    enableEyunFilter();
    const user = userEvent.setup();
    const onUniversalPresetSelect = vi.fn();
    render(
      <Harness
        onPresetChange={vi.fn()}
        onUniversalPresetSelect={onUniversalPresetSelect}
      />,
    );
    const host = await screen.findByTestId("host");
    await user.click(
      within(host).getByRole("button", {
        name: /providerPreset.group.universal/,
      }),
    );
    expect(
      within(host).queryByRole("button", { name: "NewAPI" }),
    ).not.toBeInTheDocument();
    await user.click(within(host).getByRole("button", { name: "自定义网关" }));
    expect(onUniversalPresetSelect).toHaveBeenCalledWith(
      expect.objectContaining({ providerType: "custom_gateway" }),
    );
  });
});
