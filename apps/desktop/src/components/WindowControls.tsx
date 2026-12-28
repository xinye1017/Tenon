import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isTauriRuntime } from "../api";

interface NavigatorWithUAData extends Navigator {
  userAgentData?: {
    platform?: string;
  };
}

/**
 * 仅在 Tauri 桌面容器且确认平台为 Windows 时渲染自绘窗口按钮。
 * 平台无法确定或非 Windows（如浏览器预览 / Linux / macOS）时返回 false，避免出现假按钮。
 */
export function isWindowsTauriRuntime(): boolean {
  if (!isTauriRuntime() || typeof navigator === "undefined") {
    return false;
  }
  const nav = navigator as NavigatorWithUAData;
  const platform = nav.userAgentData?.platform || nav.platform || "";
  return /^win/i.test(platform);
}

export function WindowControls({
  onFocusChange,
}: {
  onFocusChange?: (focused: boolean) => void;
}) {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!isWindowsTauriRuntime()) return;
    let alive = true;
    const unlisteners: (() => void)[] = [];
    const win = getCurrentWindow();

    const syncMaximized = () => {
      win
        .isMaximized()
        .then((val) => {
          if (alive) setMaximized(val);
        })
        .catch(() => {});
    };

    syncMaximized();

    win
      .onResized(() => {
        syncMaximized();
      })
      .then((unlisten) => {
        if (alive) unlisteners.push(unlisten);
        else unlisten();
      })
      .catch(() => {});

    win
      .onFocusChanged(({ payload: focused }) => {
        if (alive) onFocusChange?.(focused);
      })
      .then((unlisten) => {
        if (alive) unlisteners.push(unlisten);
        else unlisten();
      })
      .catch(() => {});

    return () => {
      alive = false;
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, [onFocusChange]);

  if (!isWindowsTauriRuntime()) {
    return null;
  }

  const win = getCurrentWindow();

  return (
    <div className="tenon-win-controls" aria-label="窗口控制">
      <button
        type="button"
        className="tenon-win-btn tenon-header-dim"
        aria-label="最小化"
        title="最小化"
        onClick={() => {
          win.minimize().catch(() => {});
        }}
      >
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
          <path d="M0 5h10" stroke="currentColor" strokeWidth="1" />
        </svg>
      </button>

      <button
        type="button"
        className="tenon-win-btn tenon-header-dim"
        aria-label={maximized ? "还原" : "最大化"}
        title={maximized ? "还原" : "最大化"}
        onClick={() => {
          win.toggleMaximize().catch(() => {});
        }}
      >
        {maximized ? (
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
            <path
              d="M2.5 2.5V0.5H9.5V7.5H7.5M0.5 2.5H7.5V9.5H0.5Z"
              fill="none"
              stroke="currentColor"
              strokeWidth="1"
            />
          </svg>
        ) : (
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
            <rect
              x="0.5"
              y="0.5"
              width="9"
              height="9"
              fill="none"
              stroke="currentColor"
              strokeWidth="1"
            />
          </svg>
        )}
      </button>

      <button
        type="button"
        className="tenon-win-btn tenon-win-btn-close tenon-header-dim"
        aria-label="关闭"
        title="关闭"
        onClick={() => {
          // 必须走 close() 以触发 src-tauri/src/lib.rs 中的 CloseRequested（托盘驻留 / 释放 AI 会话）
          win.close().catch(() => {});
        }}
      >
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
          <path
            d="M0.5 0.5l9 9M9.5 0.5l-9 9"
            stroke="currentColor"
            strokeWidth="1"
          />
        </svg>
      </button>
    </div>
  );
}
