use std::ffi::{OsStr, OsString};
use std::io;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use windows_service::service::{
    ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept,
    ServiceDependency, ServiceErrorControl, ServiceExitCode, ServiceFailureActions,
    ServiceFailureResetPeriod, ServiceInfo, ServiceStartType, ServiceState, ServiceStatus,
    ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};

const STOPPING: Duration = Duration::from_secs(30);
const NOT_INSTALLED: i32 = 1060;
const NOT_RUNNING: i32 = 1062;
/// The service takes no order in its present state.
const BUSY: i32 = 1061;

/// Calls its first argument once it is ready, and returns when the second says to stop.
pub type Main = fn(&dyn Fn(), &Receiver<()>) -> Result<(), String>;

/// A service of this computer. `main` calls its first argument once it is ready, and returns when
/// the second says to stop.
#[derive(Clone, Copy)]
pub struct Service {
    pub name: &'static str,
    pub display_name: &'static str,
    pub description: &'static str,
    /// A service that must run first.
    pub after: &'static str,
    pub main: Main,
}

static RUNNING: OnceLock<Service> = OnceLock::new();

define_windows_service!(entry, service_main);

/// Runs the service. Windows must have started this program as one.
pub fn run(service: Service) -> Result<(), String> {
    let service = RUNNING.get_or_init(|| service);
    service_dispatcher::start(service.name, entry).map_err(|error| text(&error))
}

fn service_main(_arguments: Vec<OsString>) {
    let Some(service) = RUNNING.get() else { return };
    let (stop, stopped) = channel();
    let handler = move |control| match control {
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = stop.send(());
            ServiceControlHandlerResult::NoError
        }
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    let Ok(status) = service_control_handler::register(service.name, handler) else {
        return;
    };
    let tell = |state, exit| {
        let _ = status.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
            exit_code: ServiceExitCode::Win32(exit),
            checkpoint: 0,
            wait_hint: STOPPING,
            process_id: None,
        });
    };
    tell(ServiceState::StartPending, 0);
    let result = (service.main)(&|| tell(ServiceState::Running, 0), &stopped);
    // ERROR_EXCEPTION_IN_SERVICE makes Windows start it again.
    tell(ServiceState::Stopped, if result.is_ok() { 0 } else { 1064 });
}

fn text(error: &windows_service::Error) -> String {
    match error {
        windows_service::Error::Winapi(error) => error.to_string(),
        other => other.to_string(),
    }
}

fn code(error: &windows_service::Error) -> Option<i32> {
    match error {
        windows_service::Error::Winapi(error) => error.raw_os_error(),
        _ => None,
    }
}

/// Registers the service for `program` and starts it, also at every start of Windows and again
/// after a failure.
pub fn install(service: &Service, program: &Path, arguments: &[&str]) -> Result<(), String> {
    let info = ServiceInfo {
        name: service.name.into(),
        display_name: service.display_name.into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: program.into(),
        launch_arguments: arguments.iter().map(OsString::from).collect(),
        dependencies: vec![ServiceDependency::Service(service.after.into())],
        account_name: None,
        account_password: None,
    };
    let install = || {
        let manager = ServiceManager::local_computer(
            None::<&OsStr>,
            ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
        )?;
        let access = ServiceAccess::CHANGE_CONFIG | ServiceAccess::START;
        let installed = match manager.open_service(service.name, access) {
            Ok(installed) => {
                installed.change_config(&info)?;
                installed
            }
            Err(error) if code(&error) == Some(NOT_INSTALLED) => {
                manager.create_service(&info, access)?
            }
            Err(error) => return Err(error),
        };
        installed.set_description(service.description)?;
        installed.update_failure_actions(ServiceFailureActions {
            reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(60)),
            reboot_msg: None,
            command: None,
            actions: Some(vec![ServiceAction {
                action_type: ServiceActionType::Restart,
                delay: Duration::from_secs(1),
            }]),
        })?;
        installed.set_failure_actions_on_non_crash_failures(true)?;
        installed.start::<&OsStr>(&[])
    };
    install().map_err(|error| text(&error))
}

/// Stops the service and waits until it ended. One that is not there or not running is fine.
pub fn stop(service: &Service) -> Result<(), String> {
    end(service, false).map_err(|error| text(&error))
}

/// Stops the service and removes it.
pub fn uninstall(service: &Service) -> Result<(), String> {
    end(service, true).map_err(|error| text(&error))
}

fn end(service: &Service, delete: bool) -> windows_service::Result<()> {
    let manager = ServiceManager::local_computer(None::<&OsStr>, ServiceManagerAccess::CONNECT)?;
    let access = ServiceAccess::STOP | ServiceAccess::QUERY_STATUS | ServiceAccess::DELETE;
    let installed = match manager.open_service(service.name, access) {
        Err(error) if code(&error) == Some(NOT_INSTALLED) => return Ok(()),
        other => other?,
    };
    // One that is starting or stopping takes no order yet, so ask until it has ended.
    let deadline = Instant::now() + STOPPING;
    let stopped = loop {
        let state = installed.query_status()?.current_state;
        if state == ServiceState::Stopped {
            break Ok(());
        }
        if Instant::now() >= deadline {
            let late = io::Error::new(io::ErrorKind::TimedOut, "the service did not stop");
            break Err(windows_service::Error::Winapi(late));
        }
        if matches!(state, ServiceState::Running | ServiceState::Paused) {
            match installed.stop() {
                Err(error) if !matches!(code(&error), Some(NOT_RUNNING | BUSY)) => {
                    break Err(error);
                }
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    // Marked for deletion also when it did not stop: it is then gone after a restart.
    if delete {
        installed.delete()?;
    }
    stopped
}
