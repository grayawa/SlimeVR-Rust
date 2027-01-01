import { useOnboarding } from '@/hooks/onboarding';
import { useLocalization } from '@fluent/react';
import { useState } from 'react';
import { SkipSetupWarningModal } from '@/components/onboarding/SkipSetupWarningModal';
import classNames from 'classnames';
import { Typography } from '@/components/commons/Typography';
import { Button } from '@/components/commons/Button';

import { ResetButton } from '@/components/home/ResetButton';
import { ResetType } from 'solarxr-protocol';
import { useWebsocketAPI } from '@/hooks/websocket-api';

export function MountingChoose() {
  const { l10n } = useLocalization();
  const { applyProgress, skipSetup, state } = useOnboarding();
  const [animated, setAnimated] = useState(false);
  const [showWarning, setShowWarning] = useState(false);

  const [walking, setWalking] = useState(false);
  const [prepared, setPrepared] = useState(false);
  const [started, setStarted] = useState(false);
  const { walkStatus, stepMounting, isConnected } = useWebsocketAPI();

  applyProgress(0.55);

  if (walking) {
    const status = prepared ? (started ? walkStatus : 'idle') : 'prepare';
    const action = status === 'ready' ? 'apply' : 'start';
    return (
      <div className="flex flex-col items-center justify-center h-full px-4 overflow-y-auto">
        <div className="flex flex-col gap-5 max-w-xl bg-background-60 rounded-lg p-6">
          <Typography variant="main-title">
            {l10n.getString('onboarding-choose_mounting-step_mounting')}
          </Typography>
          <Typography>{l10n.getString('walk-guide')}</Typography>
          <div className="p-4 rounded-lg bg-background-70">
            <Typography>{l10n.getString('walk-' + status)}</Typography>
          </div>
          <div className="flex gap-3">
            <Button
              variant="secondary"
              onClick={() => {
                if (started) stepMounting('cancel');
                setStarted(false);
                setPrepared(false);
                setWalking(false);
              }}
            >
              {l10n.getString('onboarding-automatic_mounting-prev_step')}
            </Button>
            {status === 'prepare' && (
              <ResetButton
                type={ResetType.Full}
                onReseted={() => setPrepared(true)}
              />
            )}
            {status === 'done' && (
              <Button
                variant="primary"
                to={
                  state.alonePage ? '/' : '/onboarding/body-proportions/scaled'
                }
              >
                {l10n.getString(
                  state.alonePage
                    ? 'onboarding-automatic_mounting-return-home'
                    : 'onboarding-automatic_mounting-next'
                )}
              </Button>
            )}
            {!['prepare', 'waiting', 'recording', 'done'].includes(status) && (
              <Button
                variant="primary"
                disabled={!isConnected}
                onClick={() => {
                  setStarted(true);
                  stepMounting(action);
                }}
              >
                {l10n.getString('walk-' + action)}
              </Button>
            )}
          </div>
        </div>
      </div>
    );
  }

  return (
    <>
      <div className="flex flex-col gap-5 h-full items-center w-full xs:justify-center relative overflow-y-auto px-4 pb-4">
        <div className="flex flex-col gap-8 justify-center">
          <div className="xs:w-10/12 xs:max-w-[666px]">
            <Typography variant="main-title">
              {l10n.getString('onboarding-choose_mounting')}
            </Typography>
            <Typography variant="standard" whitespace="whitespace-pre-line">
              {l10n.getString('onboarding-choose_mounting-description')}
            </Typography>
          </div>
          <div
            className={classNames(
              'grid xs:grid-cols-2 lg:grid-cols-3 w-full xs:flex-row mobile:flex-col gap-4 [&>div]:grow'
            )}
          >
            <div
              className={classNames(
                'rounded-lg p-4 flex relative',
                !state.alonePage && 'bg-background-70',
                state.alonePage && 'bg-background-60'
              )}
            >
              <div className="bg-accent-background-30 absolute -left-4 -top-5 p-1.5 rounded-lg">
                <Typography variant="vr-accessible" italic>
                  {l10n.getString(
                    'onboarding-choose_mounting-auto_mounting-label-v2'
                  )}
                </Typography>
              </div>
              <div className="flex flex-col gap-4 ">
                <div className="flex flex-grow flex-col gap-4 max-w-sm">
                  <div>
                    <Typography variant="main-title" bold>
                      {l10n.getString(
                        'onboarding-choose_mounting-auto_mounting'
                      )}
                    </Typography>
                  </div>
                  <div>
                    <Typography>
                      {l10n.getString(
                        'onboarding-choose_mounting-auto_mounting-description'
                      )}
                    </Typography>
                  </div>
                </div>
                <Button
                  variant="primary"
                  to={'/onboarding/mounting/auto'}
                  className="self-start mt-auto"
                  state={{ alonePage: state.alonePage }}
                >
                  {l10n.getString('onboarding-manual_mounting-auto_mounting')}
                </Button>
              </div>
            </div>
            <div
              className={classNames(
                'rounded-lg p-4 flex flex-col gap-4 max-w-sm',
                state.alonePage ? 'bg-background-60' : 'bg-background-70'
              )}
            >
              <Typography variant="main-title" bold>
                {l10n.getString('onboarding-choose_mounting-step_mounting')}
              </Typography>
              <Typography>
                {l10n.getString(
                  'onboarding-choose_mounting-step_mounting-description'
                )}
              </Typography>
              <Button
                variant={state.alonePage ? 'tertiary' : 'secondary'}
                className="self-start mt-auto"
                onClick={() => setWalking(true)}
              >
                {l10n.getString('onboarding-choose_mounting-step_mounting')}
              </Button>
            </div>
            <div
              className={classNames(
                'rounded-lg p-4 flex flex-row relative',
                !state.alonePage && 'bg-background-70',
                state.alonePage && 'bg-background-60'
              )}
            >
              <div className="flex flex-col gap-4">
                <div className="flex flex-grow flex-col gap-4 max-w-sm">
                  <div>
                    <img
                      onMouseEnter={() => setAnimated(() => true)}
                      onAnimationEnd={() => setAnimated(() => false)}
                      src="/images/boxslime.webp"
                      className={classNames(
                        'absolute w-[100px] -right-2 -top-10',
                        animated && 'animate-[bounce_1s_1]'
                      )}
                    />
                    <Typography variant="main-title" bold>
                      {l10n.getString(
                        'onboarding-choose_mounting-manual_mounting'
                      )}
                    </Typography>
                  </div>
                  <div>
                    <Typography>
                      {l10n.getString(
                        'onboarding-choose_mounting-manual_mounting-description'
                      )}
                    </Typography>
                  </div>
                </div>

                <Button
                  variant={!state.alonePage ? 'secondary' : 'tertiary'}
                  to="/onboarding/mounting/manual"
                  className="self-start mt-auto"
                  state={{ alonePage: state.alonePage }}
                >
                  {l10n.getString(
                    'onboarding-automatic_mounting-manual_mounting'
                  )}
                </Button>
              </div>
            </div>
          </div>
          {!state.alonePage && (
            <Button
              variant="secondary"
              className="self-start"
              to="/onboarding/trackers-assign"
            >
              {l10n.getString('onboarding-previous_step')}
            </Button>
          )}
        </div>
      </div>
      <SkipSetupWarningModal
        accept={skipSetup}
        onClose={() => setShowWarning(false)}
        isOpen={showWarning}
      />
    </>
  );
}
