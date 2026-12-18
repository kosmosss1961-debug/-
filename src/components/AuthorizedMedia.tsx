import React, { useEffect, useState } from 'react';
import { fetchAuthorizedMediaBlobUrl } from '../api/telegramApi';

interface AuthorizedAvatarProps {
  src?: string;
  alt: string;
  initials: string;
  accentBg: string;
  className?: string;
}

export const AuthorizedAvatar: React.FC<AuthorizedAvatarProps> = ({
  src,
  alt,
  initials,
  accentBg,
  className = 'w-11 h-11',
}) => {
  const [blobUrl, setBlobUrl] = useState<string | null>(null);

  useEffect(() => {
    if (!src) {
      setBlobUrl(null);
      return;
    }
    if (!src.startsWith('/api/tg/')) {
      setBlobUrl(src);
      return;
    }
    const controller = new AbortController();
    let created: string | null = null;
    fetchAuthorizedMediaBlobUrl(src, controller.signal)
      .then((url) => {
        created = url;
        setBlobUrl(url);
      })
      .catch(() => {
        setBlobUrl(null);
      });
    return () => {
      controller.abort();
      if (created && created.startsWith('blob:')) {
        URL.revokeObjectURL(created);
      }
    };
  }, [src]);

  if (blobUrl) {
    return (
      <img
        src={blobUrl}
        alt={alt}
        referrerPolicy="no-referrer"
        className={`${className} rounded-full object-cover shrink-0`}
      />
    );
  }

  return (
    <div
      className={`${className} rounded-full flex items-center justify-center font-display font-semibold text-xs text-white shrink-0`}
      style={{ backgroundColor: accentBg }}
    >
      {initials}
    </div>
  );
};

interface AuthorizedMediaPreviewProps {
  src: string;
  alt: string;
  kind: 'photo' | 'video';
  className?: string;
}

export const AuthorizedMediaPreview: React.FC<AuthorizedMediaPreviewProps> = ({
  src,
  alt,
  kind,
  className = 'w-full max-h-[260px] object-cover block',
}) => {
  const [blobUrl, setBlobUrl] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    if (!src.startsWith('/api/tg/')) {
      setBlobUrl(src);
      setLoading(false);
      return;
    }
    const controller = new AbortController();
    let created: string | null = null;
    setLoading(true);
    fetchAuthorizedMediaBlobUrl(src, controller.signal)
      .then((url) => {
        created = url;
        setBlobUrl(url);
      })
      .catch(() => {
        setBlobUrl(null);
      })
      .finally(() => setLoading(false));
    return () => {
      controller.abort();
      if (created && created.startsWith('blob:')) {
        URL.revokeObjectURL(created);
      }
    };
  }, [src]);

  if (loading) {
    return (
      <div
        className="w-full h-44 rounded-xl flex items-center justify-center text-xs"
        style={{ backgroundColor: 'var(--vx-bg-elevated)', color: 'var(--vx-text-muted)' }}
      >
        Загрузка из Telegram DC...
      </div>
    );
  }

  if (!blobUrl) {
    return (
      <div
        className="w-full h-36 rounded-xl flex items-center justify-center text-xs"
        style={{ backgroundColor: 'var(--vx-bg-elevated)', color: 'var(--vx-text-muted)' }}
      >
        Медиа недоступно
      </div>
    );
  }

  if (kind === 'video') {
    return (
      <video
        src={blobUrl}
        controls
        playsInline
        preload="metadata"
        className={className}
      />
    );
  }

  return (
    <img
      src={blobUrl}
      alt={alt}
      referrerPolicy="no-referrer"
      className={className}
    />
  );
};
