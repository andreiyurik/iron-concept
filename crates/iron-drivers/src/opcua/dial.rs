use std::sync::Arc;

use opcua_client::transport::{
    Connector, RequestRecv, SecureChannelState, StreamConnection, StreamConnector, TcpTransport, TransportConfiguration,
};
use opcua_client::ConnectionSource;
use opcua_core::comms::tcp_codec::TcpCodec;
use opcua_types::{EndpointDescription, Error, StatusCode};
use tokio_util::codec::FramedRead;

use crate::tcp::{self, Tcp};

pub(super) struct Dial(pub Tcp);

pub(super) struct Dialled {
    tcp: Tcp,
    url: String,
}

impl ConnectionSource for Dial {
    type Builder = Dialled;

    fn get_connector(&self, endpoint: &EndpointDescription) -> Result<Dialled, Error> {
        Ok(Dialled { tcp: self.0.clone(), url: endpoint.endpoint_url.as_ref().to_string() })
    }
}

impl Connector for Dialled {
    type Transport = TcpTransport;

    async fn connect(
        &self,
        channel: Arc<SecureChannelState>,
        outgoing: RequestRecv,
        config: TransportConfiguration,
    ) -> Result<TcpTransport, Error> {
        let open = |url: String, decoding| {
            let tcp = self.tcp.clone();
            async move {
                let stream = tcp::connect(tcp).await.map_err(|e| Error::new(StatusCode::BadCommunicationError, e.to_string()))?;
                let (reader, writer) = tokio::io::split(stream);
                Ok(StreamConnection::new(FramedRead::new(reader, TcpCodec::new(decoding)), writer, url))
            }
        };
        StreamConnector::new(open, self.url.clone()).connect(channel, outgoing, config).await
    }

    fn default_endpoint(&self) -> EndpointDescription {
        EndpointDescription::from(self.url.as_str())
    }
}
