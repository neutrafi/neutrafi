'use client';

import { useEffect, useRef, useState } from 'react';

function formatTime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return '0:00';
  const total = Math.floor(seconds);
  const minutes = Math.floor(total / 60);
  const secs = total % 60;
  return `${minutes}:${secs.toString().padStart(2, '0')}`;
}

export function Clip({ name, caption }: { name: string; caption?: string }) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const frameRef = useRef<HTMLDivElement>(null);
  const [reduced, setReduced] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [started, setStarted] = useState(false);
  const [userPaused, setUserPaused] = useState(false);
  const [progress, setProgress] = useState(0);
  const [time, setTime] = useState('0:00');
  const [duration, setDuration] = useState('0:00');

  useEffect(() => {
    const query = window.matchMedia('(prefers-reduced-motion: reduce)');
    const update = () => setReduced(query.matches);
    update();
    query.addEventListener('change', update);
    return () => query.removeEventListener('change', update);
  }, []);

  useEffect(() => {
    const video = videoRef.current;
    if (!video) return;
    const prefersReduced = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    if (reduced || prefersReduced) {
      video.pause();
      return;
    }

    const target = frameRef.current;
    if (!target) return;
    let onScreen = true;

    if ('IntersectionObserver' in window) {
      const observer = new IntersectionObserver(
        (entries) => {
          for (const entry of entries) {
            onScreen = entry.isIntersecting;
            if (entry.isIntersecting) {
              if (!userPaused) video.play().catch(() => {});
            } else {
              video.pause();
            }
          }
        },
        { threshold: 0.25 },
      );
      observer.observe(target);
      return () => observer.disconnect();
    }

    if (onScreen && !userPaused) video.play().catch(() => {});
  }, [reduced, userPaused]);

  const toggle = () => {
    const video = videoRef.current;
    if (!video) return;
    if (video.paused) {
      setUserPaused(false);
      video.play().catch(() => {});
    } else {
      setUserPaused(true);
      video.pause();
    }
  };

  const onTimeUpdate = () => {
    const video = videoRef.current;
    if (!video) return;
    const d = video.duration;
    if (Number.isFinite(d) && d > 0) {
      setDuration(formatTime(d));
      setProgress((video.currentTime / d) * 100);
      setTime(formatTime(video.currentTime));
    }
  };

  const onLoadedMetadata = () => {
    const video = videoRef.current;
    if (!video) return;
    if (Number.isFinite(video.duration)) setDuration(formatTime(video.duration));
  };

  return (
    <figure className="clip">
      <div className="frame glass">
        <div
          className="screen"
          ref={frameRef}
          data-reduced={reduced ? 'true' : undefined}
        >
          <video
            ref={videoRef}
            src={`/docs/clips/${name}.mp4`}
            width={1600}
            height={1000}
            muted
            loop
            playsInline
            preload="none"
            aria-label={caption ?? `${name} clip`}
            onPlay={() => setPlaying(true)}
            onPlaying={() => setStarted(true)}
            onPause={() => setPlaying(false)}
            onTimeUpdate={onTimeUpdate}
            onLoadedMetadata={onLoadedMetadata}
          />
          {/* A video's own poster loads at once. This picture waits until it is near the screen. */}
          {!started && (
            <img
              src={`/docs/clips/${name}.jpg`}
              alt=""
              width={1600}
              height={1000}
              loading="lazy"
            />
          )}
          {!playing && (
            <button
              type="button"
              className="clip-play-big"
              aria-label="Play clip"
              onClick={toggle}
            >
              <svg viewBox="0 0 24 24" aria-hidden="true">
                <path d="M8 5v14l11-7z" fill="currentColor" />
              </svg>
            </button>
          )}
          <div className="ctrl">
            {started && (
              <span className="time">
                {time} / {duration}
              </span>
            )}
            <button
              type="button"
              className="clip-toggle"
              aria-label={playing ? 'Pause clip' : 'Play clip'}
              onClick={toggle}
            >
              {playing ? (
                <svg viewBox="0 0 24 24" aria-hidden="true">
                  <path d="M7 5h3.5v14H7zM13.5 5H17v14h-3.5z" fill="currentColor" />
                </svg>
              ) : (
                <svg viewBox="0 0 24 24" aria-hidden="true">
                  <path d="M8 5v14l11-7z" fill="currentColor" />
                </svg>
              )}
            </button>
          </div>
          <div className="clip-bar" aria-hidden="true">
            <i style={{ transform: `scaleX(${progress / 100})` }} />
          </div>
        </div>
      </div>
      {caption ? <figcaption>{caption}</figcaption> : null}
    </figure>
  );
}
