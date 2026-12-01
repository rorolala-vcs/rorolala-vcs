use std::fmt;
use std::io;

use rorolala_errors::{AddrError, BincodeError, IoError, JsonError};
use rorolala_utils_lazyffi::lazyffi;

use crate::Supported;

/// Everything that can go wrong while an action runs.
///
/// The two sides of an action exchange values over one channel, so a context
/// with no channel, a value that will not fit a frame, and a channel that fails
/// are all the same kind of thing to a caller: the exchange did not happen. Every
/// protocol-level failure is one of these.
///
/// The I/O and codec failures carry the stand-in types from `rorolala-errors`: the
/// errors they come from are foreign, so they cannot cross the C ABI, and what a caller
/// gets instead is what those errors said.
#[derive(Debug)]
#[lazyffi(export = RolaActionError)]
pub enum ActionError {
    /// The action context has no channel, so nothing can be exchanged with the peer.
    NoChannel,
    /// The side that owns a value held none to send, which its side should never do.
    MissingValue,
    /// An object the exchange was being made for was held by neither side, so there was
    /// nowhere for it to come from.
    MissingObject,
    /// A value was longer than a frame can carry.
    ValueTooLarge,
    /// The channel failed.
    Io(IoError),
    /// A value could not be encoded, or a frame could not be decoded.
    Codec(BincodeError),
    /// A store on one side could not produce or take what the exchange needed.
    Store(String),
    /// No action answers to the id asked for.
    UnknownAction(u16),
    /// The two ends share no version of any API, so there is nothing they can ask each other for.
    NoCommonVersion {
        /// What this end can run.
        ours: Supported,
        /// What the other end can run.
        theirs: Supported,
    },
    /// What an action produced could not be turned into JSON.
    Json {
        /// What the failure said.
        message: String,
        /// The line it was found on.
        line: usize,
        /// The column it was found on.
        column: usize,
    },
    /// The target a caller named would not read as an address.
    Addr(AddrError),
    /// The session could not be established: a key could not be read, the peer could not
    /// be reached, or the identity it proved was not the one expected.
    Auth(rorolala_auth::Error),
    /// A file the action had to read or write could not be.
    ///
    /// It is kept apart from [`Io`](Self::Io), which is the channel, because the two are acted on
    /// differently: a channel that failed is a peer to reach, while a file that failed is a place to
    /// give access to, and the side it failed on is not always the one a caller would guess, since
    /// the Vault's own Layout is a file to the Vault. The path is carried in the message, because a
    /// failure that says "access is denied" and nothing else says nothing a reader can go and look at.
    LocalFile(IoError),
    /// The side that took what an exchange carried could not produce it again.
    ///
    /// A value crosses as frames that are written and read and never acknowledged, so a side that has
    /// sent everything knows only that it wrote it. What the other side says at the end of a
    /// direction is whether it can produce what it took, and a key it cannot is a key that is not
    /// here, whatever either side believed a moment ago. The message names the first such key, since
    /// what a caller does about it is look at that content.
    NotConfirmed(String),
    /// The connection the action was to be spoken over could not be made, or it ended before the
    /// exchange did.
    ///
    /// It is told apart from [`Io`](Self::Io), which is a channel that failed once it was open,
    /// because a caller acts on the two differently: a channel that fails is a peer that went away,
    /// while this is the leg *to* the peer, a program that is not installed here, a host that
    /// cannot be reached, or a daemon on the far side that says, in its own words on its own
    /// standard error, why it will not serve. The message is that leg's own sentence, so what a
    /// caller prints says which of them it was.
    Transport(String),
}

impl ActionError {
    /// The failure a value that would not encode is handed over as.
    #[must_use]
    pub fn json(source: JsonError) -> Self {
        let (message, line, column) = source.into_parts();

        Self::Json {
            message,
            line,
            column,
        }
    }
}

impl fmt::Display for ActionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoChannel => formatter.write_str("the action context has no channel"),
            Self::MissingValue => formatter.write_str("the owning side held no value to send"),
            Self::MissingObject => {
                formatter.write_str("an object the exchange needed is held by neither side")
            }
            Self::ValueTooLarge => formatter.write_str("a value was too long to frame"),
            Self::Io(source) => write!(formatter, "the channel failed: {source}"),
            Self::Codec(source) => {
                write!(formatter, "a value could not cross the channel: {source}")
            }
            Self::Store(source) => write!(formatter, "the store failed: {source}"),
            Self::UnknownAction(id) => write!(formatter, "no action answers to id {id}"),
            Self::NoCommonVersion { .. } => {
                formatter.write_str("the two ends share no version of any action API")
            }
            Self::Json { message, .. } => {
                write!(
                    formatter,
                    "what the action produced would not encode: {message}"
                )
            }
            Self::Addr(source) => write!(formatter, "{source}"),
            Self::Auth(source) => {
                write!(formatter, "the session could not be established: {source}")
            }
            Self::LocalFile(source) => {
                write!(formatter, "a file could not be read or written: {source}")
            }
            Self::NotConfirmed(what) => {
                write!(
                    formatter,
                    "the side that took it could not produce it again: {what}"
                )
            }
            Self::Transport(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for ActionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            // The two carry the same kind of failure, an `io` error, whichever side of the exchange
            // it failed on, so one arm says it for both.
            Self::Io(source) | Self::LocalFile(source) => Some(source),
            Self::Codec(source) => Some(source),
            Self::Addr(source) => Some(source),
            Self::Auth(source) => Some(source),
            _ => None,
        }
    }
}

impl From<io::Error> for ActionError {
    fn from(source: io::Error) -> Self {
        Self::Io(source.into())
    }
}

impl From<bincode2::Error> for ActionError {
    fn from(source: bincode2::Error) -> Self {
        Self::Codec(source.into())
    }
}

impl From<rorolala_auth::Error> for ActionError {
    fn from(source: rorolala_auth::Error) -> Self {
        Self::Auth(source)
    }
}

impl rorolala_errors::Failure for ActionError {
    /// The name of the way this failed, as a program reads it.
    ///
    /// Every way of failing is named apart, since which one it was is the whole of what a
    /// caller can act on: the sentences differ, and so does what may be done about them.
    fn name(&self) -> &'static str {
        match self {
            Self::NoChannel => "action_error_no_channel",
            Self::MissingValue => "action_error_missing_value",
            Self::MissingObject => "action_error_missing_object",
            Self::ValueTooLarge => "action_error_value_too_large",
            Self::Io(_) => "action_error_io",
            Self::Codec(_) => "action_error_codec",
            Self::Store(_) => "action_error_store",
            Self::UnknownAction(_) => "action_error_unknown_action",
            Self::NoCommonVersion { .. } => "action_error_no_common_version",
            Self::Json { .. } => "action_error_json",
            Self::Addr(_) => "action_error_addr",
            Self::Auth(_) => "action_error_auth",
            Self::LocalFile(_) => "action_error_local_file",
            Self::NotConfirmed(_) => "action_error_not_confirmed",
            Self::Transport(_) => "action_error_transport",
        }
    }

    /// What happened, in the library's own words.
    ///
    /// A library has one voice and speaks in it: a program running a command has its own
    /// language to say this in, and says it there. What is handed over here is what the
    /// failure itself can say, which is why it is [`Display`](fmt::Display) and nothing
    /// else.
    fn reason(&self) -> String {
        self.to_string()
    }
}

rorolala_errors::failure!(ActionError);

#[cfg(test)]
mod tests {
    use std::error::Error as _;
    use std::io;

    use rorolala_errors::Failure as _;

    use super::ActionError;

    #[test]
    fn a_variant_with_no_cause_says_what_happened() {
        assert_eq!(
            ActionError::NoChannel.to_string(),
            "the action context has no channel"
        );
        assert_eq!(
            ActionError::MissingValue.to_string(),
            "the owning side held no value to send"
        );
        assert_eq!(
            ActionError::MissingObject.to_string(),
            "an object the exchange needed is held by neither side"
        );
        assert_eq!(
            ActionError::ValueTooLarge.to_string(),
            "a value was too long to frame"
        );
        assert_eq!(
            ActionError::UnknownAction(7).to_string(),
            "no action answers to id 7"
        );
    }

    #[test]
    fn a_store_that_failed_says_what_it_said() {
        assert_eq!(
            ActionError::Store("the storage failed".to_owned()).to_string(),
            "the store failed: the storage failed"
        );
    }

    #[test]
    fn a_variant_with_no_cause_has_no_source() {
        for error in [
            ActionError::NoChannel,
            ActionError::MissingValue,
            ActionError::MissingObject,
            ActionError::ValueTooLarge,
            ActionError::UnknownAction(1),
            ActionError::Store(String::new()),
        ] {
            assert!(error.source().is_none());
        }
    }

    #[test]
    fn an_io_failure_becomes_a_failed_channel() {
        let error = ActionError::from(io::Error::new(io::ErrorKind::PermissionDenied, "denied"));

        assert!(matches!(error, ActionError::Io(_)));
        assert_eq!(error.to_string(), "the channel failed: denied");
        assert!(error.source().is_some());
    }

    #[test]
    fn a_file_that_could_not_be_read_is_told_apart_from_a_channel_that_failed() {
        // The two are the same kind of failure to `io`, and not the same thing to a caller: one is a
        // peer to reach, the other a path to give access to. The path is part of what is said,
        // because a reader told only "access is denied" has nowhere to look.
        let error = ActionError::LocalFile(rorolala_errors::IoError::new(
            rorolala_errors::IoErrorKind::PermissionDenied,
            "`D:\\work\\.rola\\cache\\origin\\truth`: access is denied".to_owned(),
        ));

        assert_eq!(
            error.to_string(),
            "a file could not be read or written: `D:\\work\\.rola\\cache\\origin\\truth`: access is denied"
        );
        assert!(error.source().is_some());
        assert_eq!(error.name(), "action_error_local_file");
    }

    #[test]
    fn a_connection_that_could_not_be_made_says_what_the_leg_said() {
        // What is carried is the sentence of the leg that failed, so a reader is told which of
        // them it was rather than that "the channel" failed.
        let error = ActionError::Transport("ssh could not be started: no such file".to_owned());

        assert_eq!(error.to_string(), "ssh could not be started: no such file");
        assert_eq!(error.name(), "action_error_transport");
        assert!(error.source().is_none());
    }

    #[test]
    fn a_codec_failure_becomes_a_value_that_would_not_cross() {
        let raw = bincode2::deserialize::<u32>(&[]).unwrap_err();
        let error = ActionError::from(raw);

        assert!(matches!(error, ActionError::Codec(_)));
        assert!(
            error
                .to_string()
                .starts_with("a value could not cross the channel:")
        );
        assert!(error.source().is_some());
    }

    #[test]
    fn an_auth_failure_becomes_a_session_that_would_not_establish() {
        let error = ActionError::from(rorolala_auth::Error::Malformed);

        assert!(matches!(error, ActionError::Auth(_)));
        assert_eq!(
            error.to_string(),
            "the session could not be established: a key or signature was malformed"
        );
        assert!(error.source().is_some());
    }
}
